"""Run a bounded locate → repair → holdout trial on a fresh synthetic project."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time


CLI = Path(__file__).resolve().parents[1] / 'target/release/catd'
TASKS = {
    'step_count': ('billing.rounding', 'x // 4', (7, 2),
                   [(x, len(range(0, x, 4))) for x in range(17)],
                   'Why does step_count miss the last group for seven elements?'),
    'next_hour': ('clock.rules', 'x + 1', (23, 0),
                  [(x, (x + 1) % 24) for x in range(24)],
                  'Why does next_hour produce 24 instead of midnight?'),
    'cutoff_reached': ('alarm.levels', 'x > 5', (5, True),
                       [(x, x >= 5) for x in range(12)],
                       'Why does cutoff_reached miss the threshold at five?'),
}
TEST = 'spec/logic_test.py'
HOLDOUT = 'independent.py'


def git(repo, *args):
    return subprocess.check_output(['git', *args], cwd=repo, timeout=8, text=True,
        env={'PATH': '/usr/bin:/bin', 'GIT_CONFIG_GLOBAL': '/dev/null', 'GIT_CONFIG_NOSYSTEM': '1'}).strip()


def fixture(repo, name):
    module, expression, (x, y), checks, _ = TASKS[name]
    source = module.replace('.', '/') + '.py'
    imports = f'from {module} import {name}\nimport unittest\n'

    def write(path, text):
        file = repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(text.encode())

    git(repo, 'init', '-q', '--template=')
    for i in range(100):
        write(f'extras/file{i}.py', f'item = {i}\n')
    for i in range(4):
        write(f'archive/decoy{i}.py', f'def {name}(x):\n    return x + {i+1}\n')
    write(source, f'def {name}(x):\n    return {expression}\n')
    write('src/use.py', f'from {module} import {name}\nresult = {name}({x})\n')
    write(TEST, imports + 'class Tests(unittest.TestCase):\n    def test_value(self):\n'
          + f'        self.assertEqual({name}({x}), {y})\n')
    write(HOLDOUT, imports + 'class Extra(unittest.TestCase):\n    def test_independent(self):\n'
          + ''.join(f'        self.assertEqual({name}({a}),{b})\n' for a, b in checks))
    git(repo, 'add', '.')
    git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'trial')
    return source, git(repo, 'rev-parse', 'HEAD')


def approved(lookup, base, source):
    pairs = lookup['candidates']
    return (lookup['base'] == base and lookup['candidates_truncated'] is False and len(pairs) == 1
            and pairs[0]['file'] == source and pairs[0]['test'] == TEST)


def trial(name, model, port, binary=CLI):
    start = time.monotonic()
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / 'repo'
        repo.mkdir()
        source, base = fixture(repo, name)
        cli = [binary, '--db', Path(tmp) / 'ledger', '--json']
        lookup = json.loads(subprocess.check_output(cli + ['locate', name, '--repo', repo], timeout=15))
        if not approved(lookup, base, source):
            return dict(passed=False, error='unapproved candidate')
        # Only the host fixture supplies the paths. Never execute a path from a lookup response.
        command = cli + ['repair', TASKS[name][-1], '--repo', repo, '--expect-head', base,
                         '--file', source, '--test', TEST, '--holdout', HOLDOUT,
                         '--model', model, '--port', str(port), '--attempts', '4',
                         '--max-output-tokens', '1024', '--timeout-secs', '45']
        try:
            run = subprocess.run(command, capture_output=True, timeout=65)
        except subprocess.TimeoutExpired:
            run = subprocess.CompletedProcess(command, 124, b'')
        totals = json.loads(subprocess.check_output(cli + ['status'], timeout=10))['totals']
        calls = totals['calls'] + totals['unreported_calls']
        result = json.loads(run.stdout) if run.returncode == 0 else {}
        passed = (result.get('base') == base and result.get('file') == source and result.get('test') == TEST
                  and result.get('tests') == result.get('holdout_tests') == result.get('baseline_failures') == 1
                  and totals['unreported_calls'] == 0 and result.get('attempts') == calls and 1 <= calls <= 4
                  and isinstance(result.get('patch'), str) and bool(result['patch'].strip()))
        if git(repo, 'rev-parse', 'HEAD') != base or git(repo, 'status', '--porcelain'):
            raise ValueError('fixture changed')
        return dict(passed=passed, base=base, candidate=lookup['candidates'][0],
                    seconds=round(time.monotonic() - start, 3), usage=totals, calls=calls,
                    exit_code=run.returncode, holdout_inputs=len(TASKS[name][3]) if passed else 0,
                    patch=result['patch'] if passed else None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--task', required=True, choices=[*TASKS, 'all'])
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', type=int, default=11434)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535 or not args.model.strip():
        parser.error('invalid port or model')
    success = True
    for name in TASKS if args.task == 'all' else [args.task]:
        try:
            row = trial(name, args.model, args.port)
        except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
            row = dict(passed=False, error=type(error).__name__)
        print(json.dumps(dict(task=name, **row)), flush=True)
        success &= row['passed']
    return int(not success)


if __name__ == '__main__':
    raise SystemExit(main())
