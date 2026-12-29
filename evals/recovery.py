"""Measure verified recovery after first attempts on fixed offline repair batches."""
import json
from pathlib import Path
import tempfile

from evals import facts, handoff, retry, transfer
from evals.experience import arguments

FIRST = {'invalid_edit', 'unchanged', 'rejected', 'visible_failed', 'independent_failed', 'verified'}


def summarize(metrics, trace):
    report = dict(complete=metrics['complete'], calls=metrics['calls'] + metrics['unreported'],
                  reported_tokens=metrics['tokens'], unreported=metrics['unreported'],
                  invalid=metrics['invalid'], seconds=metrics['seconds'], rows=None)
    if not metrics['complete']:
        return report
    rows = {}
    for name, task in trace.items():
        steps, calls = task['attempt_outcomes'], task['calls']
        passed = name in metrics['passed']
        if (not steps or steps[0] not in FIRST or not set(steps) <= FIRST | {'repeated'}
                or 'verified' in steps[:-1]
                or (steps[-1] == 'verified') != passed or len(steps) != len(calls)):
            raise ValueError('inconsistent attempt outcomes')
        row = rows.setdefault(steps[0], dict(tasks=0, verified=0, retries=0, repeated=0,
                                             tokens=0, retry_tokens=0))
        row['tasks'] += 1
        row['verified'] += int(passed)
        row['retries'] += len(steps) - 1
        row['repeated'] += steps.count('repeated')
        tokens = [call['input'] + call['output'] for call in calls]
        row['tokens'] += sum(tokens)
        row['retry_tokens'] += sum(tokens[1:])
    totals = dict(tasks=report['calls'] - metrics['retries'], verified=len(metrics['passed']),
                  retries=metrics['retries'], repeated=metrics['repeated'], tokens=metrics['tokens'])
    if any(sum(row[key] for row in rows.values()) != total for key, total in totals.items()):
        raise ValueError('inconsistent recovery totals')
    return dict(report, rows=rows)


def run(args):
    groups = {}
    for tag, cases in [('development', retry.TRAIN), ('exceptions', facts.HELD),
                       ('held', retry.HELD_OUT), ('variants', transfer.VARIANTS)]:
        with tempfile.TemporaryDirectory() as folder:
            tmp = Path(folder).resolve()
            repo = tmp/'repo'
            repo.mkdir()
            frozen = json.dumps(retry.fixture(repo, cases))
            groups[tag] = summarize(*handoff.measure(tmp, frozen, tag, cases, 'control', args.model, args.port))
    return dict(groups=groups, complete=all(g['complete'] for g in groups.values()),
                calls=sum(g['calls'] for g in groups.values()),
                reported_tokens=sum(g['reported_tokens'] for g in groups.values()))


if __name__ == '__main__':
    print(json.dumps(run(arguments(__doc__))))
