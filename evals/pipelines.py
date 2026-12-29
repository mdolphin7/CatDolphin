"""Measure verified repairs in disposable two-stage workflows."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

from evals import compact, retry
from evals.experience import arguments
from evals.watch_trial import commit_pair

SHIPPING = (
    ('units_due', 'orders.due', 'INCLUDED = 5', None, 'x - INCLUDED', 2, lambda x: max(0, x-5),
     'Subtract INCLUDED free units from an order of x units, with a minimum of zero.'),
    ('cartons', 'boxes.pack', 'SIZE = 9', None, 'x // SIZE', 11, lambda x: (x+8)//9,
     'Count cartons of SIZE needed for x units, including partially filled cartons.'),
)
BOOKING = (
    ('bill_hours', 'rent.hours', 'MINUTES = 15', None, 'x // MINUTES', 17, lambda x: (x+14)//15,
     'Count each started interval of MINUTES minutes for x minutes.'),
    ('capped_fee', 'rent.invoice', 'CAP = 21', None, 'x * 4', 8, lambda x: min(21, 4*x),
     'Charge four per interval up to a maximum total of CAP.'),
)
_cases = {case[0]: case for case in compact.CASES}
WORKFLOWS = {
    'shipping': (SHIPPING, [(1, 0), (5, 0), (6, 1), (14, 1), (15, 2), (50, 5)]),
    'booking': (BOOKING, [(0, 0), (1, 4), (16, 8), (75, 20), (76, 21), (90, 21)]),
    'admission': ((_cases['bundles'], _cases['admission']), [(0, 0), (1, 7), (6, 7), (7, 14), (30, 35), (31, 0)]),
    'credits': ((_cases['credit'], _cases['balance']), [(0, 0), (2, 0), (3, 3), (9, 27), (10, 28), (20, 28)]),
}


def fixture(repo, cases, expected):
    repo.mkdir()
    plan = retry.fixture(repo, cases)
    first, second = [case[0] for case in cases]
    for i in range(100):
        (repo/f'archive_{i}.py').write_text(f'def unrelated_{i}(): return {i}\n')
    (repo/'policy/shared.py').write_text(''.join(case[2] + '\n' for case in cases))
    imports = ''.join(f'from {case[1]} import {case[0]}\n' for case in cases)
    (repo/'workflow.py').write_text(imports + f'def combined(x): return {second}({first}(x))\n')
    (repo/'combined.py').write_text('from workflow import combined\nimport unittest\n'
                                    'class Suite(unittest.TestCase):\n    def test_pipeline(self):\n'
                                    f'        for x, y in {expected}: self.assertEqual(combined(x), y)\n')
    return commit_pair(repo, plan, [first, second])


def measure(args, tmp, cases, expected):
    repo = tmp/'repo'
    plan = fixture(repo, cases, expected)
    names = plan['integration']['tasks']
    cli = [retry.CLI, '--json', '--db', tmp/'ledger']
    command = cli + ['repair', names[0], '--also', names[1], '--plan-stdin', '--verify-pair',
                     '--preflight-integration', '--repo', repo, '--model', args.model, '--port', str(args.port),
                     '--attempts', '4', '--timeout-secs', '45', '--max-output-tokens', '1024']
    start = time.monotonic()
    out = subprocess.run(command, input=json.dumps(plan), capture_output=True, text=True, timeout=120)
    report = json.loads(out.stdout)
    status = json.loads(subprocess.check_output(cli + ['status'], timeout=10))
    tasks, integration = report['tasks'], report['integration']
    delivered = integration == 'passed'
    parent, *children = status['runs']
    if (parent['id'] != report['run_id'] or parent['state'] != ('succeeded' if delivered else 'failed')
            or len(children) != 2 or len(tasks) != 2
            or any(child['parent'] != parent['id'] or child['id'] != task['run_id']
                   or child['state'] != task['state'] or child['usage'] != task['usage']
                   or task['retries'] != max(0, len(task['attempt_outcomes']) - 1)
                   for child, task in zip(children, tasks))
            or report['retries'] != sum(task['retries'] for task in tasks)):
        raise ValueError('inconsistent pipeline ledger')
    if (report['base'] != plan['base'] or retry.git(repo, 'rev-parse', 'HEAD') != plan['base']
            or retry.git(repo, 'status', '--porcelain') or [t['name'] for t in tasks] != names
            or status['active'] or status['totals'] != report['usage'] or report['cancelled'] or report['skipped']
            or integration not in ('passed', 'failed', 'skipped', 'error', 'timeout')
            or (integration == 'skipped') != bool(report['failed']) or out.returncode != int(not delivered)
            or delivered != ('combined_patch' in report)):
        raise ValueError('inconsistent pipeline result')
    batch = retry.summarize(plan, report, 4, start)
    if delivered and (not batch['complete'] or report['combined_patch'] != ''.join(t['receipt']['patch'] for t in tasks)):
        raise ValueError('unverified delivery')
    return dict(integration=integration, verified=len(batch['passed']),
                recovered=sum(t['state'] == 'succeeded' and t['retries'] > 0 for t in tasks),
                complete=batch['complete'] and integration not in ('error', 'timeout'),
                calls=batch['calls'] + batch['unreported'], reported_tokens=batch['tokens'],
                unreported=batch['unreported'], invalid=batch['invalid'], retries=batch['retries'],
                repeated=batch['repeated'], seconds=batch['seconds'])


def summarize(groups):
    delivered = sum(g['integration'] == 'passed' for g in groups.values())
    complete = all(g['complete'] for g in groups.values())
    totals = {key: sum(g[key] for g in groups.values()) for key in ('calls', 'reported_tokens', 'seconds')}
    totals['seconds'] = round(totals['seconds'], 3)
    per_delivery = {k: round(v / delivered, 3) for k, v in totals.items()} if complete and delivered else None
    return dict(groups=groups, complete=complete, delivered=delivered, per_delivery=per_delivery, **totals)


def run(args):
    groups = {}
    for tag, (cases, expected) in WORKFLOWS.items():
        with tempfile.TemporaryDirectory() as folder:
            groups[tag] = measure(args, Path(folder).resolve(), cases, expected)
    return summarize(groups)


if __name__ == '__main__':
    print(json.dumps(run(arguments(__doc__))))
