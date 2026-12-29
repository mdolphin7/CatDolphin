"""Test one retry limit in a disposable project. Never change execution policy."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

from evals.experience import arguments
from evals.project import CLI, git

# Symbol, module, policy, guard, faulty expression, visible input, oracle, goal.
TRAIN = (
    ('billing_ticks', 'account.time', 'WINDOW = 11', 'x <= 0', 'x // WINDOW', 12,
     lambda x: (x + 10) // 11,
     'Count all started billing intervals for a nonnegative duration, including partial intervals of WINDOW minutes.'),
    ('final_fare', 'fares.passenger', 'OFF = 4', 'x < 0', 'x - OFF', 2,
     lambda x: max(0, x - 4), 'Reduce fare by OFF without making it negative.'),
    ('later_slot', 'schedule.slot', 'COUNT = 8', 'x < 0', 'x + 3', 5,
     lambda x: (x + 3) % 8, 'Move forward by three slots, wrapping to zero every COUNT slots.'),
    ('reward_limit', 'scores.bonus', 'MAXIMUM = 21', 'x <= 0', 'x * 3', 9,
     lambda x: min(21, 3 * x), 'Award three points per completed action, up to MAXIMUM points.'),
)
# Separate inputs and functions. Freeze before evaluating the candidate.
HELD_OUT = (
    ('postage', 'shipping.fee', 'RATE = 9', 'x >= 7', 'x + RATE', 3,
     lambda x: 9 * x if x < 7 else 0, 'Charge RATE per parcel. Shipping is free for seven or more parcels.'),
    ('open_seats', 'tickets.room', 'SEATS = 17', 'x >= SEATS', 'SEATS + x', 6,
     lambda x: max(0, 17 - x), 'Return the unsold seats after selling x out of SEATS, never below zero.'),
    ('zone_after', 'dispatch.zone', 'ZONES = 9', 'x < 0', 'x + 2', 8,
     lambda x: (x + 2) % 9, 'Advance by two zones modulo ZONES.'),
    ('tray_count', 'kitchen.trays', 'SLOTS = 12', 'x == 0', 'x // SLOTS', 17,
     lambda x: (x + 11) // 12, 'Count trays for x items with SLOTS per tray. Count a partly filled tray.'),
)


def fixture(repo, cases=None):
    def write(path, text):
        target = repo/path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(text.encode())

    git(repo, 'init', '-q', '--template=')
    tasks = []
    for name, module, setting, guard, expr, x, oracle, goal in (TRAIN + HELD_OUT if cases is None else cases):
        source = module.replace('.', '/') + '.py'
        policy, wrapper = f'policy/{name}.py', f'chain/{name}.py'
        test, hidden = f'spec/test_{name}.py', f'independent/{name}.py'
        write(policy, setting + '\n')
        header = f'from policy.{name} import {setting.split()[0]}\n'
        if guard is None:
            body = f'def {name}(x):\n    return {expr}\n'
        else:
            body = ('def unrelated(x):\n    return x - 1\n\n'
                    f'def {name}(x):\n    if {guard}:\n        return 0\n    return {expr}\n'
                    '\ndef other(x):\n    return x + 1\n')
        write(source, header + body)
        write(test, f'from {module} import {name}\nimport unittest\nclass Tests(unittest.TestCase):\n'
              f'    def test_value(self):\n        self.assertEqual({name}({x}), {oracle(x)})\n')
        write(wrapper, f'from {module} import {name}\ndef total(x):\n    return {name}(x) * 7 + 3\n')
        write(hidden, f'from chain.{name} import total\nimport unittest\nclass Checks(unittest.TestCase):\n'
              '    def test_invisible(self):\n' + ''.join(
                  f'        self.assertEqual(total({i}), {7 * oracle(i) + 3})\n' for i in range(56)))
        tasks.append(dict(name=name, symbol=name, file=source, test=test, goal=goal,
                          holdout=hidden, shared_modules=[policy], holdout_modules=[wrapper]))
    git(repo, 'add', '.')
    git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'trial')
    return dict(root=str(repo), base=git(repo, 'rev-parse', 'HEAD'), tasks=tasks)


def measure(cli, frozen, names, cap, options, *, evidence=None, trace=None):
    plan = json.loads(frozen)
    repo, base = Path(plan['root']), plan['base']

    def check():
        if (repo.resolve() != repo or git(repo, 'rev-parse', 'HEAD') != base
                or git(repo, 'status', '--porcelain')):
            raise ValueError('fixture changed')

    check()
    command = cli + ['repair', names[0], '--plan-stdin', '--record-experience', '--repo', repo,
                     '--attempts', str(cap), *options]
    for name in names[1:]:
        command.extend(['--also', name])
    start = time.monotonic()
    out = subprocess.run(command, input=frozen, capture_output=True, text=True, timeout=45 * len(names) + 30)
    check()
    report = json.loads(out.stdout)
    history = json.loads(subprocess.check_output(cli + ['experience', '--repo', repo, '--retry-limits'], timeout=10))
    tasks = report['tasks']
    if (report['base'] != base or [t['name'] for t in tasks] != names or report['cancelled'] or report['skipped']
            or history['batches'] != [report['run_id']] or out.returncode != int(bool(report['failed']))
            or any(history[k] != report[k] for k in ('succeeded', 'failed', 'usage', 'retries'))):
        raise ValueError('inconsistent batch')
    summary = summarize(plan, report, cap, start)
    if evidence is not None:
        evidence.update({t['name']: (t['attempt_outcomes'], t['receipt']) for t in tasks})
        if ('--compact-repeats' in options) != ('compacted_retries' in report):
            raise ValueError('unexpected compaction mode')
        folded = report.get('compacted_retries', 0)
        if type(folded) is not int or not 0 <= folded <= sum(
                t['attempt_outcomes'][:-1].count('repeated') for t in tasks):
            raise ValueError('inconsistent compaction count')
        summary['compacted_retries'] = folded
    if trace is not None:
        for task in tasks:
            trace[task['name']] = {key: task[key] for key in ('run_id', 'elapsed_ms', 'attempt_outcomes', 'usage')}
    return summary, history['retry_limits']


def summarize(plan, report, cap, start):
    tasks, base = report['tasks'], plan['base']
    approved = {t['name']: t for t in plan['tasks']}
    usage = report['usage']
    incomplete = []
    passed, costs = [], {}
    for task in tasks:
        name, receipt = task['name'], task['receipt']
        u = task['usage']
        calls = u['calls']
        costs[name] = dict(calls=calls, tokens=u['input'] + u['output'])
        known = (not u['unreported_calls'] and not u['invalid_calls']
                 and calls == len(task['attempt_outcomes']) <= cap and u['output'] <= 1024)
        if task['state'] == 'succeeded':
            if not (receipt and receipt['run_id'] == task['run_id'] and receipt['base'] == base
                    and all(receipt[k] == approved[name][k] for k in ('file', 'test'))
                    and receipt['tests'] == receipt['holdout_tests'] == receipt['baseline_failures'] == 1
                    and 1 <= receipt['attempts'] == calls <= cap
                    and 1 <= receipt['holdout_checks'] <= receipt['candidate_checks'] <= calls
                    and task['attempt_outcomes'][-1:] == ['verified'] and receipt['patch'].strip()):
                raise ValueError('invalid verification receipt')
            passed.append(name)
        elif not (task['state'] == 'failed' and receipt is None
                  and ((task['failure_reason'] == 'attempt_budget' and calls == cap)
                       or (task['failure_reason'] == 'output_budget' and 2 <= calls < cap and u['output'] == 1024))):
            known = False
        if not known:
            incomplete.append(name)
    if (len(passed) != report['succeeded'] or len(tasks) - len(passed) != report['failed']
            or any(sum(t['usage'][key] for t in tasks) != value for key, value in usage.items())):
        raise ValueError('inconsistent successes')
    summary = dict(attempts=cap, passed=passed, costs=costs, complete=not incomplete,
                   calls=usage['calls'], retries=report['retries'], invalid=usage['invalid_calls'],
                   unreported=usage['unreported_calls'], tokens=usage['input'] + usage['output'],
                   seconds=round(time.monotonic() - start, 3))
    if incomplete:
        summary['incomplete_tasks'] = incomplete
    for code in ('invalid_edit', 'unchanged', 'repeated'):
        summary[code] = sum(t['attempt_outcomes'].count(code) for t in tasks)
    return summary


def decide(control, limited):
    if control['costs'].keys() != limited['costs'].keys():
        raise ValueError('different task sets')
    if not control['complete'] or not limited['complete']:
        return 'incomplete'
    if not control['passed']:
        return 'no_control_success'
    if set(control['passed']) - set(limited['passed']):
        return 'regression'
    if any(limited['costs'][name][k] > cost[k] for name, cost in control['costs'].items()
           for k in ('tokens', 'calls')):
        return 'cost_regression'
    if limited['tokens'] >= control['tokens'] or limited['calls'] >= control['calls']:
        return 'no_gain'
    return 'observed_gain'


def run(args, tmp):
    start = time.monotonic()
    repo = tmp/'repo'
    repo.mkdir()
    plan = fixture(repo)
    training, held = ([case[0] for case in group] for group in (TRAIN, HELD_OUT))
    if (plan['root'] != str(repo) or len(set(training + held)) != len(training + held)
            or len({t['file'] for t in plan['tasks']}) != len(training + held)
            or [t['name'] for t in plan['tasks']] != training + held):
        raise ValueError('invalid task split')
    frozen = json.dumps(plan)
    model = args.model
    options = ('--model', model, '--port', str(args.port), '--timeout-secs', '45', '--max-output-tokens', '1024')
    batches = {}

    def batch(tag, names, limit):
        cli = [CLI, '--json', '--db', tmp/tag]
        batches[tag], replay = measure(cli, frozen, names, limit, options)
        return replay

    replay = batch('training', training, 4)
    train = batches['training']
    candidate = next((row['attempts'] for row in replay if 1 <= row['attempts'] < 4
                      and not row['lost_successes'] and row['skipped_reported_tokens'] > 0), None)
    decision = 'not_qualified' if train['complete'] else 'incomplete'
    saved = None
    if train['complete'] and train['passed'] and candidate:
        batch('control', held, 4)
        if batches['control']['complete'] and batches['control']['passed']:
            batch('limited', held, candidate)
            decision = decide(batches['control'], batches['limited'])
            if decision != 'incomplete':
                saved = batches['control']['tokens'] - batches['limited']['tokens']
        else:
            decision = 'no_control_success' if batches['control']['complete'] else 'incomplete'
    else:
        candidate = None
    return dict(model=model, decision=decision, candidate=candidate, batches=batches,
                qualification_tokens=sum(b['tokens'] for tag, b in batches.items() if tag != 'limited'),
                total_reported_tokens=sum(b['tokens'] for b in batches.values()),
                paired_tokens_saved=saved, seconds=round(time.monotonic() - start, 3))


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(run(arguments(__doc__), Path(folder).resolve())))
