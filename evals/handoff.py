"""Compare two offline controls and estimate a bounded switch without routing any calls."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from evals import retry

DEVELOPMENT = (
    ('started_weeks', 'rent.time', 'DAYS = 7', None, 'x // DAYS', 15,
     lambda x: (x+6)//7, 'Charge one week per started block of DAYS days.'),
    ('bill_limit', 'plans.month', 'CEILING = 23', 'x <= 0', 'x * 2', 16,
     lambda x: min(23, 2*x), 'Double the amount up to CEILING.'),
    ('vehicles_left', 'fleet.stock', 'FLEET = 32', None, 'FLEET + x', 12,
     lambda x: max(32-x, 0), 'Return remaining vehicles after x assignments with minimum zero.'),
    ('dial', 'scale.face', 'MARKS = 15', 'x < 0', 'x + 4', 12,
     lambda x: (x+4)%15, 'Advance by four marks, wrapping to zero at MARKS.'),
)
HELD_OUT = (
    ('extra_requests', 'plans.calls', 'FREE = 12', None, 'x + FREE', 17,
     lambda x: max(x-12, 0), 'Return only the requests above FREE, with a lower bound of zero.'),
    ('work_blocks', 'hours.used', 'BLOCK = 14', 'x <= 0', 'x // BLOCK', 17,
     lambda x: (x+13)//14, 'Count each started block of BLOCK minutes, including partial blocks.'),
    ('loyalty', 'club.points', 'LIMIT = 43', 'x <= 0', 'x * 5', 10,
     lambda x: min(43, x*5), 'Award five points per visit up to LIMIT points.'),
    ('next_stop', 'transit.loop', 'STOPS = 17', None, 'x + 2', 16,
     lambda x: (x+2)%17, 'Move two stops forward on a circular route numbered zero through STOPS minus one.'),
)


def attach_usage(trace, events, alias):
    # A fresh four-task ledger fits in one events page. Never infer usage from text.
    calls = [e for e in events if e['kind'] in ('usage', 'usage_missing')]
    for task in trace.values():
        n = len(task['attempt_outcomes'])
        rows, calls = calls[:n], calls[n:]
        if not 1 <= n <= 4 or len(rows) != n:
            raise ValueError('missing calls')
        for i, row in enumerate(rows, 1):
            if (row['kind'] != 'usage' or row['run_id'] != task['run_id']
                    or row['call_id'] != str(i) or row['model'] != alias
                    or not 0 <= row['output'] <= 512 or not 0 <= row['cached'] <= row['input']):
                raise ValueError('inconsistent call')
        if any(sum(r[key] for r in rows) != task['usage'][key] for key in ('input', 'output', 'cached')):
            raise ValueError('inconsistent usage')
        task['calls'] = rows
    if calls:
        raise ValueError('unexpected calls')


def simulate(primary, secondary):
    if primary.keys() != secondary.keys():
        raise ValueError('different tasks')
    usage = {role: dict(calls=0, input=0, output=0) for role in ('primary', 'secondary')}
    switched, passed = [], []
    for name, task in primary.items():
        other = secondary[name]
        switch = task['attempt_outcomes'][:2] == ['unchanged', 'unchanged']
        parts = [('primary', task, 4)]
        if switch:
            switched.append(name)
            parts = [('primary', task, 2), ('secondary', other, 2)]
        # Whole control durations conservatively bound the measured prefixes.
        if sum(t['elapsed_ms'] + 1 for _, t, _ in parts) > 45000:
            return None
        remaining = 1024
        for role, source, limit in parts:
            for call in source['calls'][:limit]:
                # First two fresh secondary requests each had a 512-token cap.
                if role == 'secondary' and remaining < 512:
                    return None
                remaining -= call['output']
                if remaining < 0:
                    return None
                usage[role]['calls'] += 1
                for key in ('input', 'output'):
                    usage[role][key] += call[key]
            if 'verified' in source['attempt_outcomes'][:limit]:
                passed.append(name)
    calls = sum(u['calls'] for u in usage.values())
    return dict(switched=switched, passed=passed, usage=usage, calls=calls, retries=calls-len(primary),
                tokens=sum(u['input'] + u['output'] for u in usage.values()))


def compare(controls, traces):
    result = dict(measured=controls, simulated=None,
                  actual_reported_tokens=sum(c['tokens'] for c in controls.values()))
    if not all(c['complete'] for c in controls.values()):
        return dict(result, decision='incomplete')
    sim = simulate(traces['primary'], traces['secondary'])
    if sim is None:
        return dict(result, decision='budget_uncertain')
    lost = {role: sorted(set(c['passed']) - set(sim['passed'])) for role, c in controls.items()}
    decision = 'regression' if any(lost.values()) else 'no_gain'
    if decision == 'no_gain' and all(len(sim['passed']) > len(c['passed']) for c in controls.values()):
        decision = 'more_verified'
    result.update(simulated=sim, lost=lost, decision=decision)
    return result


def measure(tmp, frozen, group, cases, role, alias, port):
    cli = [retry.CLI, '--json', '--db', tmp/f'{group}-{role}']
    trace = {}
    metrics, _ = retry.measure(cli, frozen, [c[0] for c in cases], 4,
                               ['--model', alias, '--port', str(port), '--timeout-secs', '45',
                                '--max-output-tokens', '1024'], trace=trace)
    if metrics['complete']:
        attach_usage(trace, json.loads(subprocess.check_output(cli+['events'], timeout=10)), alias)
    return dict(metrics, model=alias), trace


def run(tmp, primary, secondary):
    if (primary[0].strip() == secondary[0].strip()
            or any(not name.strip() or not name.isprintable() or len(name.encode()) > 256
                   or not 1 <= port <= 65535 for name, port in (primary, secondary))):
        raise ValueError('select two distinct local model aliases and valid ports')
    repo = tmp/'repo'
    repo.mkdir()
    cases = DEVELOPMENT + HELD_OUT
    if any(len({c[i] for c in cases}) != len(cases) for i in (0, 1)):
        raise ValueError('overlapping tasks')
    frozen = json.dumps(retry.fixture(repo, cases))
    results = {}
    for group, tasks in [('development', DEVELOPMENT), ('held_out', HELD_OUT)]:
        controls, traces = {}, {}
        for role, endpoint in [('primary', primary), ('secondary', secondary)]:
            controls[role], traces[role] = measure(tmp, frozen, group, tasks, role, *endpoint)
        results[group] = compare(controls, traces)
    return dict(groups=results, actual_calls=sum(c['calls'] + c['unreported'] for r in results.values()
                                                  for c in r['measured'].values()),
                actual_reported_tokens=sum(r['actual_reported_tokens'] for r in results.values()))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for role in ['primary', 'secondary']:
        parser.add_argument('--'+role, required=True)
        parser.add_argument('--'+role+'-port', type=int, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(run(Path(folder).resolve(), (args.primary, args.primary_port),
                             (args.secondary, args.secondary_port))))
