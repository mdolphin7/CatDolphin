"""Compare duplicate reply compaction on a frozen synthetic project. Never activate a policy."""
import json
from pathlib import Path
import tempfile

from evals import retry
from evals.experience import arguments

# Independent of the freight and storage cases that motivated the experiment.
CASES = (
    ('rental_days', 'booking.period', 'DAY = 24', 'x <= 0', 'x // DAY', 25,
     lambda x: (x + 23) // 24, 'Bill each started DAY of rental, including a partial day.'),
    ('paid_calls', 'service.quota', 'FREE = 13', 'x < 0', 'x + FREE', 16,
     lambda x: max(0, x - 13), 'Return calls above the free quota FREE, with a minimum of zero.'),
    ('credit', 'store.points', 'CAP = 37', 'x <= 0', 'x * 4', 12,
     lambda x: min(x * 4, 37), 'Award four credits per purchase up to a total of CAP credits.'),
    ('remaining', 'venue.space', 'LIMIT = 31', 'x >= LIMIT', 'LIMIT + x', 8,
     lambda x: max(0, 31 - x), 'Return remaining capacity after x bookings out of LIMIT seats.'),
    ('bundles', 'stock.bags', 'SIZE = 6', None, 'x // SIZE', 13,
     lambda x: (x + 5) // 6, 'Count bundles of SIZE items, including a partial final bundle.'),
    ('balance', 'travel.credit', 'BONUS = 9', None, 'x - BONUS', 2,
     lambda x: max(0, x - 9), 'Subtract BONUS without taking the balance below zero.'),
    ('admission', 'event.tickets', 'PRICE = 7', None, 'x + PRICE', 3,
     lambda x: 7 * x if x <= 5 else 0, 'Charge PRICE per guest. Groups of six or more enter free.'),
    ('duration', 'playback.track', 'END = 19', None, 'x + END', 22,
     lambda x: min(x, 19), 'Return the duration x capped at END.'),
)


def decide(control, compact, same_results):
    if not control['complete'] or not compact['complete']:
        return 'incomplete'
    if set(control['passed']) - set(compact['passed']):
        return 'regression'
    if not same_results:
        return 'changed_results'
    if not control['passed']:
        return 'no_control_success'
    if any(compact['costs'][name][key] > cost[key] for name, cost in control['costs'].items()
           for key in ('tokens', 'calls')):
        return 'cost_regression'
    if not compact['compacted_retries'] or compact['tokens'] >= control['tokens']:
        return 'no_gain'
    return 'observed_savings'


def run(args, tmp):
    repo = tmp/'repo'
    repo.mkdir()
    frozen = json.dumps(retry.fixture(repo, CASES))
    names = [case[0] for case in CASES]
    options = ['--model', args.model, '--port', str(args.port), '--timeout-secs', '45',
               '--max-output-tokens', '1024']
    batches, evidence = {}, {}
    for tag, flags in [('control', []), ('compact', ['--compact-repeats'])]:
        # Independent ledgers give the same run IDs. Keep the full receipts in memory only.
        evidence[tag] = {}
        batches[tag], _ = retry.measure([retry.CLI, '--json', '--db', tmp/tag], frozen, names,
                                        4, options + flags, evidence=evidence[tag])
    control, compact = batches.values()
    same = evidence['control'] == evidence['compact']
    decision = decide(control, compact, same)
    return dict(model=args.model, decision=decision, batches=batches, same_results=same,
                total_reported_tokens=control['tokens'] + compact['tokens'],
                paired_tokens_saved=None if decision == 'incomplete' else control['tokens'] - compact['tokens'])


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(run(arguments(__doc__), Path(folder).resolve())))
