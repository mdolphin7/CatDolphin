"""Compare fixed public facts in synthetic repair goals with the original goals offline."""
import json
from pathlib import Path
import tempfile
import time

from evals import retry
from evals.experience import arguments
from evals.transfer import compare

# Freeze separate cases, including exceptions to simple rounding and wrapping.
HELD = (
    ('paid_pages', 'printshop.invoice', 'FREE = 6', None, 'x - FREE', 3,
     lambda x: max(0, x - 6), 'Count billable pages after FREE included pages, with a minimum of zero.'),
    ('rental_days', 'rental.days', 'HOURS = 24', None, 'x // HOURS', 0,
     lambda x: max(1, (x + 23) // 24), 'Bill each started day of HOURS hours. Always bill at least one day.'),
    ('next_bay', 'depot.loading', 'BAYS = 10', None, 'x + 1', 10,
     lambda x: x % 10 + 1, 'Advance to the next bay in a cycle numbered one through BAYS.'),
    ('crate_total', 'freight.cargo', 'SPACE = 8', None, 'x // SPACE', 8,
     lambda x: (x + 6) // 7, 'Count crates needed for x units. Reserve one of SPACE slots in each crate for padding.'),
)


def pair(args, tmp, cases):
    repo = tmp/'repo'
    repo.mkdir()
    plan = retry.fixture(repo, cases)
    names = [case[0] for case in cases]
    if [task['name'] for task in plan['tasks']] != names or len(set(names)) != len(names):
        raise ValueError('unexpected task selection')
    options = ['--model', args.model, '--port', str(args.port), '--timeout-secs', '45', '--max-output-tokens', '1024']

    def batch(tag, tasks):
        cli = [retry.CLI, '--json', '--db', tmp/tag]
        return retry.measure(cli, json.dumps(dict(plan, tasks=tasks)), names, 4, options)[0]

    # Only operator-authored literals from the case definitions, never file contents.
    goals = [dict(task, goal=task['goal'] + ' Public policy: ' + case[2] + '.')
             for task, case in zip(plan['tasks'], cases)]
    control = batch('control', plan['tasks'])
    explicit = batch('explicit', goals)
    return dict(control=control, explicit=explicit, **compare(control, explicit))


def run(args):
    start = time.monotonic()
    groups = {}
    for tag, cases in [('development', retry.TRAIN), ('held', HELD)]:
        with tempfile.TemporaryDirectory() as folder:
            groups[tag] = pair(args, Path(folder).resolve(), cases)
    batches = [group[key] for group in groups.values() for key in ('control', 'explicit')]
    return dict(groups=groups, complete=all(b['complete'] for b in batches),
                reported_tokens=sum(b['tokens'] for b in batches),
                actual_calls=sum(b['calls'] + b['unreported'] for b in batches),
                seconds=round(time.monotonic() - start, 3))


if __name__ == '__main__':
    print(json.dumps(run(arguments(__doc__))))
