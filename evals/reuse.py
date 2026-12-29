"""Probe a verified subtraction rule on new tasks in one disposable project."""
import argparse
import json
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


def comparison(seed, control, fallback, elapsed, baseline):
    result = dict(control_seconds=round(baseline, 3), trial_seconds=round(elapsed, 3),
                  control_calls=control['calls'], trial_calls=seed['calls'] + fallback['calls'] + fallback['unreported'],
                  trial_tokens=seed['tokens'] + fallback['tokens'], fallback_tokens=fallback['tokens'],
                  decision='incomplete', outcomes=None, token_delta=None)
    if not fallback['complete']:
        return result
    # The probe must have verified exactly HELD before fallback is allowed.
    trial = {c[0] for c in HELD} | set(fallback['passed'])
    before = set(control['passed'])
    labels = {(True, True): 'kept', (True, False): 'lost', (False, True): 'gained', (False, False): 'missed'}
    outcomes = [labels[name in before, name in trial] for name, *_ in HELD + NEGATIVE]
    return dict(result, outcomes=outcomes, decision='regression' if before - trial else 'compared',
                token_delta=result['trial_tokens'] - control['tokens'])


def run(args, *, fallback=False):
    start = time.monotonic()
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder).resolve()
        repo = tmp/'repo'
        repo.mkdir()
        targets = HELD + NEGATIVE
        frozen = json.dumps(retry.fixture(repo, SEEDS + targets))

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
        extra = {'fallback': None} if fallback else {}
        complete = seed['complete'] and control['complete']
        probe = None
        if eligible and complete:
            # Construct fresh proposals from fixed public fixture identifiers only.
            actions = []
            for target in targets:
                unit = target[2].split()[0]
                actions.append(dict(line=3, replacement=f'return x - {unit} if x > {unit} else 0'))
            # The fixture transports one proposal per task through the normal CLI sandbox.
            # Its synthetic usage is isolated from all real model totals.
            with model_server(actions) as port:
                checked = batch('probe', targets, 'fixture', port, 1, evidence, seconds=10 if fallback else 45)
            complete = checked['complete']
            outcomes = [evidence[c[0]][0] for c in targets]
            probe = dict(attempts=checked['calls'], seconds=checked['seconds'],
                         verified=sum(c[0] in checked['passed'] for c in HELD),
                         false_matches=sum(c[0] in checked['passed'] for c in NEGATIVE),
                         expected=complete and outcomes == [['verified'], ['verified'],
                                                           ['visible_failed'], ['independent_failed']])
            if fallback and probe['expected']:
                retried = batch('fallback', NEGATIVE, args.model, args.port, 3, seconds=35)
                real.append(retried)
                complete = retried['complete']
                elapsed = time.monotonic() - trial_start - baseline
                extra['fallback'] = comparison(seed, control, retried, elapsed, baseline)
    return dict(complete=complete, recognized=eligible, probe=probe, **extra,
                seed_tokens=seed['tokens'], control_tokens=control['tokens'],
                control_held_verified=sum(c[0] in control['passed'] for c in HELD),
                seed_verified=len(seed['passed']), control_verified=len(control['passed']),
                model_calls=sum(m['calls'] + m['unreported'] for m in real),
                reported_tokens=sum(m['tokens'] for m in real),
                retries=sum(m['retries'] for m in real), repeated=sum(m['repeated'] for m in real),
                unreported=sum(m['unreported'] for m in real), invalid=sum(m['invalid'] for m in real),
                seconds=round(time.monotonic() - start, 3))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--fallback', action='store_true', help='Retry both rejected controls with the local model')
    args = arguments(__doc__, parser=parser)
    print(json.dumps(run(args, fallback=args.fallback)))
