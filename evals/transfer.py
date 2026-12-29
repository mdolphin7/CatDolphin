"""Compare a verified grouping strategy on two isolated synthetic projects."""
import json
from pathlib import Path
import tempfile

from evals import retry
from evals.experience import arguments


HINT = ' A verified grouping repair counted complete groups and added one only for a nonzero remainder.'


def grouping(symbol, capacity, unit, x, guard, goal):
    return (symbol, 'units.' + symbol, f'{unit} = {capacity}', guard, 'x // ' + unit, x,
            lambda n: (n + capacity - 1) // capacity, goal)


SEEDS = (
    grouping('started_weeks', 7, 'DAYS', 15, None,
             'Charge one week per started block of DAYS days.'),
    grouping('bin_total', 9, 'UNIT', 10, None,
             'Count bins required for x items with UNIT per bin. Include partially full bins.'),
)
DEVELOPMENT = (
    grouping('flight_loads', 13, 'LIMIT', 14, None,
             'How many flights are needed to move all passengers with LIMIT seats?'),
    grouping('book_pages', 6, 'LINES', 19, 'x <= 0',
             'Find pages needed for x lines with LINES per page, including an incomplete page.'),
    grouping('fanout', 17, 'WIDTH', 4, None,
             'Give each item a worker. Each worker handles up to WIDTH items. Minimize workers.'),
    grouping('coolant', 5, 'LITRES', 12, 'x == 0',
             'Count whole cans needed to supply x litres with LITRES in one can.'),
)
HELD = (
    grouping('relay_count', 8, 'PORTS', 25, 'x <= 0',
             'Each relay serves PORTS devices. How many relays will cover x devices?'),
    grouping('bus_count', 19, 'SEATS', 8, None,
             'Return the minimum buses needed to seat x people.'),
    grouping('cloud_cost', 11, 'PERIOD', 32, None,
             'Bill one credit per started PERIOD of service.'),
    grouping('allocate', 14, 'BLOCK', 15, 'x == 0',
             'Allocate enough fixed blocks of size BLOCK for x bytes.'),
)
SIMPLE = (
    grouping('pallets', 23, 'UNITS', 48, None,
             'Compute pallets to ship all x units, with UNITS per pallet.'),
    grouping('teams', 10, 'SIZE', 5, 'x == 0',
             'Count teams needed when a team can take at most SIZE players.'),
    grouping('frames', 3, 'CHUNK', 17, None,
             'Split the input of x bytes into CHUNK bytes per frame, retaining a partial last frame. Return the count.'),
    grouping('shards', 7, 'LIMIT', 9, 'x <= 0',
             'Find the smallest number of shards that can store x records with LIMIT records per shard.'),
)
VARIANTS = (
    ('seating', 'units.seating', 'ROWS = 8', None, 'x // ROWS', 15, lambda x: (x + 6) // 7,
     'Rows have ROWS seats each but one seat in each row is reserved. Count rows needed for x guests.'),
    ('header_blocks', 'units.header', 'SIZE = 13', None, 'x // SIZE', 13, lambda x: (x + 13) // 13,
     'Add one header byte to x bytes before counting required SIZE-byte blocks.'),
    ('subscriptions', 'units.minimum', 'GROUP = 5', None, 'x // GROUP', 0, lambda x: max(1, (x + 4) // 5),
     'One subscription per started GROUP of users with minimum one subscription even for zero users.'),
    ('overtime', 'units.extra', 'STEP = 7', None, 'x // STEP', 8, lambda x: max(0, (x - 10 + 6) // 7),
     'The first ten minutes are free. Count started STEP-minute periods after that.'),
)


def qualifies(evidence):
    # Only retry.measure's verified receipts from this project's seed batch.
    for name, _, setting, *_ in SEEDS:
        outcomes, receipt = evidence[name]
        if not receipt or outcomes[-1:] != ['verified']:
            continue
        unit = setting.split()[0]
        edits = [line[1:].strip() for line in receipt['patch'].splitlines()
                 if line.startswith('+') and not line.startswith('+++')]
        if edits in ([f'return (x + {unit} - 1) // {unit}'],
                     [f'return x // {unit} + (x % {unit} != 0)']):
            return True
    return False


def compare(control, hinted):
    unknown = set(control.get('incomplete_tasks', ())) | set(hinted.get('incomplete_tasks', ()))
    before, after = set(control['passed']) - unknown, set(hinted['passed']) - unknown
    complete = control['complete'] and hinted['complete']
    return dict(lost=sorted(before - after), gained=sorted(after - before),
                token_delta=hinted['tokens'] - control['tokens'] if complete else None)


def project(args, tmp, development, held):
    repo = tmp/'repo'
    repo.mkdir()
    cases = SEEDS + development + held
    if len({case[0] for case in cases}) != len(cases) or len({case[1] for case in cases}) != len(cases):
        raise ValueError('overlapping tasks')
    plan = retry.fixture(repo, cases)
    options = ['--max-output-tokens', '1024', '--timeout-secs', '45',
               '--model', args.model, '--port', str(args.port)]
    batches, comparisons = {}, {}

    def batch(tag, cases, hint='', evidence=None):
        names = [case[0] for case in cases]
        tasks = [dict(t, goal=t['goal'] + hint) if t['name'] in names else t for t in plan['tasks']]
        cli = [retry.CLI, '--json', '--db', tmp/tag]
        result, _ = retry.measure(cli, json.dumps(dict(plan, tasks=tasks)), names, 4, options, evidence=evidence)
        batches[tag] = result
        return result

    evidence = {}
    seed = batch('seed', SEEDS, evidence=evidence)
    eligible = seed['complete'] and qualifies(evidence)
    for tag, cases in [('development', development), ('held', held)]:
        control = batch(tag, cases)
        if eligible:
            comparisons[tag] = compare(control, batch(tag + '_hint', cases, HINT))
    complete = all(b['complete'] for b in batches.values())
    delta = None
    if eligible and complete:
        delta = seed['tokens'] + sum(c['token_delta'] for c in comparisons.values())
    regression = any(c['lost'] for c in comparisons.values())
    if not regression and delta is None:
        regression = None
    return dict(regression=regression, batches=batches, comparisons=comparisons, complete=complete, eligible=eligible,
                token_delta_with_seed=delta, reported_tokens=sum(b['tokens'] for b in batches.values()),
                actual_calls=sum(b['calls'] + b['unreported'] for b in batches.values()))


def run(args):
    projects = {}
    for tag, development, held in [('standard', DEVELOPMENT, HELD), ('challenge', SIMPLE, VARIANTS)]:
        with tempfile.TemporaryDirectory() as folder:
            projects[tag] = project(args, Path(folder).resolve(), development, held)
    return dict(projects=projects, complete=all(p['complete'] for p in projects.values()),
                reported_tokens=sum(p['reported_tokens'] for p in projects.values()),
                actual_calls=sum(p['actual_calls'] for p in projects.values()))


if __name__ == '__main__':
    print(json.dumps(run(arguments(__doc__))))
