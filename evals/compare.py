"""Score a single offline llama.cpp endpoint. Collect one JSON report per model."""
import argparse
import http.client
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

from local import CASES, PROBES, evaluate


# Keep these suites separate. Only the development cases inform prompt changes.
DEVELOPMENT = [
    ('ceil_pages', 'x // 10', [(0, 0), (1, 1), (10, 1), (11, 2), (109, 11)]),
    ('floor_zero', 'x if x < 0 else 0', [(-30, 0), (0, 0), (4, 4), (15, 15)]),
    ('cap_100', 'x if x > 100 else 100', [(90, 90), (100, 100), (150, 100), (0, 0)]),
    ('inclusive_range', '0 < x < 24', [(-1, False), (0, True), (23, True), (24, False)]),
    ('five_minute_bucket', 'x // 5', [(0, 0), (4, 0), (6, 5), (16, 15), (21, 20)]),
    ('distance', 'x', [(-7, 7), (-2, 2), (0, 0), (3, 3)]),
]
TRANSFER = [
    ('remaining', '20 - x', [(0, 20), (7, 13), (20, 0), (25, 0)]),
    ('odd', 'x % 2 == 0', [(-3, True), (0, False), (2, False), (17, True)]),
    ('minutes', 'x / 60', [(0, 0), (59, 0), (60, 1), (125, 2)]),
    ('rollover', 'x + 1', [(0, 1), (12, 13), (22, 23), (23, 0)]),
    ('threshold', 'x > 80', [(79, False), (80, True), (81, True), (100, True)]),
    ('scale', 'x * 2 + 3', [(-2, -1), (0, 5), (2, 11), (10, 35)]),
]


def probe(port, model):
    """Measure first visible text separately from llama.cpp decoding throughput."""
    request = dict(model=model, stream=True, temperature=0, max_tokens=64,
                   messages=[dict(role='user', content='Write the integers 1 to 100 separated by spaces.')])
    conn = http.client.HTTPConnection('127.0.0.1', port, timeout=45)
    first = rate = None
    try:
        start = time.monotonic()
        conn.request('POST', '/v1/chat/completions', json.dumps(request), {'Content-Type': 'application/json'})
        response = conn.getresponse()
        if response.status != 200:
            raise RuntimeError(f'probe failed with HTTP {response.status}')
        for _ in range(512):
            line = response.readline(65536)
            if not line or time.monotonic() - start >= 45:
                break
            if line.strip() == b'data: [DONE]':
                return dict(first_text_ms=first, decode_tokens_s=rate)
            if line.startswith(b'data: '):
                event = json.loads(line[6:])
                if first is None and any(c.get('delta', {}).get('content') for c in event.get('choices', [])):
                    first = round(1000 * (time.monotonic() - start), 1)
                rate = event.get('timings', {}).get('predicted_per_second', rate)
        raise RuntimeError('incomplete streaming probe')
    finally:
        conn.close()


def timed_probe(port, model):
    # A socket timeout alone cannot bound a peer that trickles partial lines.
    command = [sys.executable, '-B', __file__, '--probe-only', '--port', str(port), '--model', model]
    try:
        return json.loads(subprocess.check_output(command, timeout=45, stderr=subprocess.DEVNULL))
    except subprocess.TimeoutExpired:
        return dict(first_text_ms=None, decode_tokens_s=None, error='timeout')
    except (subprocess.CalledProcessError, json.JSONDecodeError):
        # Some servers support the task protocol but cannot stream timings.
        return dict(first_text_ms=None, decode_tokens_s=None, error='probe_failed')


def repair(args, name, expression, examples):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src, test = root / 'sample.py', root / 'test_sample.py'
        src.write_text(f'def calculate(x):\n    return {expression}\n', encoding='utf8')
        checks = ''.join(f'        self.assertEqual(calculate({x}), {y})\n' for x, y in examples)
        test.write_text('import unittest\nfrom sample import calculate\n'
                        'class Case(unittest.TestCase):\n    def test_values(self):\n' + checks, encoding='utf8')
        for command in [['init', '-q'], ['add', 'sample.py', 'test_sample.py'],
                        ['-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case']]:
            subprocess.run(['git', *command], cwd=root, check=True, timeout=10,
                           env={'PATH': '/usr/bin:/bin', 'GIT_CONFIG_GLOBAL': '/dev/null', 'GIT_CONFIG_NOSYSTEM': '1'})
        original = src.read_bytes(), test.read_bytes()
        cli = [args.binary, '--db', str(root / 'run.db'), '--json']
        start = time.monotonic()
        command = cli + ['repair', 'Fix the failing test.', '--repo', tmp, '--file', src.name,
                         '--test', test.name, '--model', args.model, '--port', str(args.port),
                         '--attempts', '2', '--timeout-secs', '45']
        try:
            run = subprocess.run(command, capture_output=True, timeout=60)
        except subprocess.TimeoutExpired:
            run = subprocess.CompletedProcess(command, 124, b'', b'')
        elapsed = time.monotonic() - start
        totals = json.loads(subprocess.check_output(cli + ['status'], timeout=10))['totals']
        result = json.loads(run.stdout) if run.returncode == 0 else {}
        responses = totals['calls'] + totals['unreported_calls']
        passed = (result.get('file') == src.name and result.get('test') == test.name
                  and result.get('attempts') == responses and 1 <= responses <= 2
                  and result.get('tests') == 1 and result.get('baseline_failures') == 1
                  and isinstance(result.get('patch'), str) and bool(result['patch'].strip())
                  and original == (src.read_bytes(), test.read_bytes()))
        return dict(case=name, passed=passed, seconds=round(elapsed, 3), exit_code=run.returncode,
                    responses=responses, missing=totals['unreported_calls'],
                    tokens=totals['input'] + totals['output'])


def summarize(rows):
    wins = sum(row['passed'] for row in rows)
    tokens = sum(row['tokens'] for row in rows)
    complete = all(not row['missing'] and row['responses'] and row['exit_code'] != 124 for row in rows)
    answers = [row for row in rows if 'cited' in row]
    fixes = [row for row in rows if 'cited' not in row]
    return dict(passed=wins, cases=len(rows), reported_tokens=tokens,
                completed_lookups=sum(r['exit_code'] == 0 for r in answers),
                correct_citations=sum(r['cited'] for r in answers),
                supported_answers=sum(r['passed'] for r in answers), lookups=len(answers),
                verified_repairs=sum(r['passed'] for r in fixes), repairs=len(fixes),
                retried_repairs=sum(r['responses'] > 1 for r in fixes),
                recovered_repairs=sum(r['responses'] > 1 and r['passed'] for r in fixes),
                tokens_per_success=round(tokens / wins, 1) if wins and complete else None,
                median_seconds=round(statistics.median(row['seconds'] for row in rows), 3))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', default='target/release/catd')
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', type=int, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--repair-suite', choices=['development', 'transfer'], help='Run only the named repair suite')
    mode.add_argument('--repair', action='store_true', help='Requires catd repair and a supported sandbox')
    parser.add_argument('--probe-only', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error('expected port 1-65535')
    if args.probe_only:
        print(json.dumps(probe(args.port, args.model)))
        return
    if args.repair_suite:
        cases = DEVELOPMENT if args.repair_suite == 'development' else TRANSFER
        rows = [repair(args, *case) for case in cases]
        print(json.dumps(dict(model=args.model, suite=args.repair_suite, rows=rows, summary=summarize(rows))))
        return
    args.stream = args.edits = False
    if args.repair:
        subprocess.run([args.binary, 'repair', '--help'], check=True, stdout=subprocess.DEVNULL, timeout=10)
    probes = [timed_probe(args.port, args.model) for _ in range(3)]
    rows = [evaluate(args, case) for case in CASES + PROBES]
    if args.repair:
        rows.extend([repair(args, 'increment', 'x - 1', [(1, 2), (-2, -1), (0, 1)]),
                     repair(args, 'double', 'x + 2', [(3, 6), (-1, -2), (0, 0)])])
    print(json.dumps(dict(model=args.model, probes=probes, rows=rows, summary=summarize(rows))))


if __name__ == '__main__':
    main()
