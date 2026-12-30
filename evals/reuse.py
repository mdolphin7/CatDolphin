"""Probe a verified subtraction rule on new tasks in one disposable project."""
import argparse
import difflib
import json
import re
import subprocess
from pathlib import Path
import tempfile
import time

from evals import retry
from evals.experience import arguments
from evals.fixture import model_server


def case(name, unit, value, example, minimum=0):
    return (name, 'billing.' + name, f'{unit} = {value}', None, 'x - ' + unit, example,
            lambda x: max(minimum, x - value), f'Subtract {unit} from x with a minimum result of {minimum}.')


SEEDS = (case('day_pass', 'REBATE', 8, 3), case('month_pass', 'CREDIT', 12, 9))
HELD = (case('parcel_fee', 'DISCOUNT', 11, 7), case('storage_fee', 'FREE', 17, 2))
EXTRA = (case('day_charge', 'COUPON', 6, 2), case('night_charge', 'CREDIT', 11, 3))
# The last task agrees on the public example but charges an extra unit above 30.
NEGATIVE = (case('floor_fee', 'OFFSET', 6, 2, 1),
            ('peak_fee', 'billing.peak', 'BASE = 7', None, 'x - BASE', 4,
             lambda x: max(0, x - 7) + int(x > 30),
             'Subtract BASE from x with a minimum result of 0. Add one when x exceeds 30.'))


def recognizes(unit, evidence):
    steps, receipt = evidence
    if not receipt or steps[-1:] != ['verified']:
        return False
    added = [line[1:].strip() for line in receipt['patch'].splitlines()
             if line.startswith('+') and not line.startswith('+++ ')]
    diff = f'x - {unit}'
    for op in ('>', '>=', '<', '<='):
        yes, no = (diff, '0') if op.startswith('>') else ('0', diff)
        for test in (f'x {op} {unit}', f'{diff} {op} 0'):
            if added == [f'return {yes} if {test} else {no}']:
                return True
    return False


def matches(task):
    # Only public, operator-authored fields from the fixed synthetic fixture.
    _, _, setting, guard, expression, _, _, goal = task
    match = re.fullmatch(r'([A-Z][A-Z_0-9]*) = [1-9][0-9]*', setting)
    if not match or guard is not None:
        return False
    unit = match[1]
    return expression == f'x - {unit}' and goal == f'Subtract {unit} from x with a minimum result of 0.'


def local_probe(tmp, frozen, held):
    """Run each fixed match in isolation and reconcile its exit, patch and ledger."""
    start = time.monotonic()
    plan = json.loads(frozen)
    repo = Path(plan['root'])
    tasks = {t['name']: t for t in plan['tasks']}
    rule = 'subtract-floor-zero'
    cli = [retry.CLI, '--json', '--db', tmp/'local']
    passed, states = set(), []
    for index, case in enumerate(held, 1):
        name = case[0]
        task = tasks[name]
        result = subprocess.run(cli + ['repair', name, '--plan-stdin', '--repo', repo,
                                       '--local-rule', rule, '--timeout-secs', '45'],
                                input=frozen, capture_output=True, text=True, timeout=55)
        if result.returncode:
            if (result.returncode != 1 or result.stdout or result.stderr.strip() not in
                    ('catd: local candidate failed visible checks', 'catd: local candidate failed independent checks')):
                raise ValueError('local verification did not finish cleanly')
            states.append('failed')
            continue
        r = json.loads(result.stdout)
        if (r['base'] != plan['base'] or r['run_id'] != index or r['local_rule'] != rule
                or any(r[k] != task[k] for k in ('file', 'test'))
                or any(r[k] != 1 for k in ('attempts', 'candidate_checks', 'holdout_checks',
                                           'baseline_failures', 'tests', 'holdout_tests'))):
            raise ValueError('invalid local receipt')
        path = task['file']
        source = (repo/path).read_text(encoding='utf-8')
        unit = case[2].split()[0]
        expected = source.replace(f'return x - {unit}', f'return x - {unit} if x > {unit} else 0')
        patch = difflib.unified_diff(source.splitlines(True), expected.splitlines(True), 'a/' + path, 'b/' + path)
        if source == expected or r['patch'] != ''.join(patch):
            raise ValueError('unexpected local patch')
        replay = tmp/str(index)
        file = replay/path
        file.parent.mkdir(parents=True)
        file.write_bytes(source.encode())
        retry.git(replay, 'init', '-q', '--template=')
        (replay/'change.diff').write_bytes(r['patch'].encode())
        retry.git(replay, 'apply', 'change.diff')
        if file.read_bytes() != expected.encode():
            raise ValueError('local replay mismatch')
        passed.add(name)
        states.append('succeeded')
    status = json.loads(subprocess.check_output(cli + ['status'], timeout=5))
    events = json.loads(subprocess.check_output(cli + ['events'], timeout=5))
    if (status['active'] or any(status['totals'].values())
            or [(r['id'], r['label'], r['state']) for r in status['runs']] !=
            [(i, 'local_repair', state) for i, state in enumerate(states, 1)]
            or [(e['run_id'], e['kind'], e.get('outcome')) for e in events] !=
            [event for i, state in enumerate(states, 1) for event in ((i, 'started', None), (i, 'finished', state))]):
        raise ValueError('inconsistent local accounting')
    return passed, dict(attempts=len(states), seconds=round(time.monotonic() - start, 3),
                        verified=len(passed), expected=len(passed) == len(held), false_matches=0, model_calls=0)


def comparison(seed, control, fallback, elapsed, baseline, *, local, targets):
    result = dict(control_seconds=round(baseline, 3), trial_seconds=round(elapsed, 3),
                  control_calls=control['calls'], trial_calls=seed['calls'] + fallback['calls'] + fallback['unreported'],
                  trial_tokens=seed['tokens'] + fallback['tokens'], fallback_tokens=fallback['tokens'],
                  decision='incomplete', outcomes=None, token_delta=None)
    if not fallback['complete']:
        return result
    trial = set(local) | set(fallback['passed'])
    before = set(control['passed'])
    labels = {(True, True): 'kept', (True, False): 'lost', (False, True): 'gained', (False, False): 'missed'}
    outcomes = [labels[name in before, name in trial] for name, *_ in targets]
    return dict(result, outcomes=outcomes, decision='regression' if before - trial else 'compared',
                token_delta=result['trial_tokens'] - control['tokens'])


def run(args, *, fallback=False, exact=False):
    if exact and fallback:
        raise ValueError('choose only one comparison')
    start = time.monotonic()
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder).resolve()
        repo = tmp/'repo'
        repo.mkdir()
        held = HELD + EXTRA if exact else HELD
        targets = held + NEGATIVE
        plan = retry.fixture(repo, SEEDS + targets)
        if exact:
            if (len(held) != 4 or len(NEGATIVE) != 2 or not all(map(matches, SEEDS + held))
                    or any(map(matches, NEGATIVE))):
                raise ValueError('unexpected fixture contract split')
            for task in plan['tasks']:
                task['goal'] += ' Input x is a plain integer.'
        frozen = json.dumps(plan)

        def batch(tag, cases, model, port, cap, evidence=None, seconds=45):
            return retry.measure([retry.CLI, '--json', '--db', tmp/tag], frozen, [c[0] for c in cases], cap,
                                 ['--model', model, '--port', str(port), '--timeout-secs', str(seconds),
                                  '--max-output-tokens', '1024'], evidence=evidence)[0]

        trial_start = time.monotonic()
        evidence = {}
        seed = batch('seed', SEEDS, args.model, args.port, 4, evidence)
        eligible = seed['complete'] and all(recognizes(c[2].split()[0], evidence[c[0]]) for c in SEEDS)
        evidence.clear()
        control_start = time.monotonic()
        control = batch('control', targets, args.model, args.port, 4)
        baseline = time.monotonic() - control_start
        real = [seed, control]
        mode = 'exact' if exact else 'fallback'
        extra = {mode: None} if exact or fallback else {}
        complete = seed['complete'] and control['complete']
        probe = None
        if eligible and complete:
            if exact:
                passed, probe = local_probe(tmp, frozen, held)
            else:
                actions = []
                for target in targets:
                    unit = target[2].split()[0]
                    actions.append(dict(line=3, replacement=f'return x - {unit} if x > {unit} else 0'))
                with model_server(actions) as port:
                    checked = batch('probe', targets, 'fixture', port, 1, evidence, seconds=10 if fallback else 45)
                complete = checked['complete']
                outcomes = [evidence[c[0]][0] for c in targets]
                expected = [['verified']] * len(held) + [['visible_failed'], ['independent_failed']]
                passed = set(checked['passed'])
                probe = dict(attempts=checked['calls'], seconds=checked['seconds'],
                             verified=sum(c[0] in passed for c in held),
                             false_matches=sum(c[0] in passed for c in NEGATIVE),
                             expected=complete and outcomes == expected and passed == {c[0] for c in held})
            if exact or (fallback and probe['expected']):
                cap, seconds = (4, 45) if exact else (3, 35)
                retried = batch(mode, NEGATIVE, args.model, args.port, cap, seconds=seconds)
                real.append(retried)
                complete = retried['complete']
                elapsed = time.monotonic() - trial_start - baseline
                extra[mode] = comparison(seed, control, retried, elapsed, baseline,
                                         local=passed, targets=targets)
                if exact:
                    extra[mode]['direct_tokens'] = extra[mode].pop('fallback_tokens')
    return dict(complete=complete, recognized=eligible, probe=probe, **extra,
                seed_tokens=seed['tokens'], control_tokens=control['tokens'],
                control_held_verified=sum(c[0] in control['passed'] for c in held),
                seed_verified=len(seed['passed']), control_verified=len(control['passed']),
                model_calls=sum(m['calls'] + m['unreported'] for m in real),
                reported_tokens=sum(m['tokens'] for m in real),
                retries=sum(m['retries'] for m in real), repeated=sum(m['repeated'] for m in real),
                unreported=sum(m['unreported'] for m in real), invalid=sum(m['invalid'] for m in real),
                seconds=round(time.monotonic() - start, 3))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--exact', action='store_true', help='Reserve all model attempts for other contracts')
    mode.add_argument('--fallback', action='store_true', help='Retry both rejected controls with the local model')
    args = arguments(__doc__, parser=parser)
    print(json.dumps(run(args, fallback=args.fallback, exact=args.exact)))
