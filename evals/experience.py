"""Paired, offline transfer experiment on disposable, explicitly planned repairs."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time

from evals.project import CLI, git

# Domain start, period, direction and user-facing goal. Only the seed teaches.
SEED = 'next_hour'
DEVELOPMENT = {
    SEED: (0, 24, 1, 'Why does next_hour produce 24 instead of midnight?'),
    'next_weekday': (0, 7, 1, 'Advance the weekday index from Sunday to Monday correctly.'),
    'next_month': (1, 12, 1, 'Advance a calendar month and wrap December to January.'),
    'advance_slot': (0, 9, 2, 'Move two slots forward in a circular buffer of nine slots.'),
    'previous_stage': (1, 5, -1, 'Move back one stage in a cycle numbered one through five.'),
}
# Separate cases reserved for confirmation after fixing the hint catalog.
TRANSFER = {
    'rotate_player': (1, 4, 1, 'After the final player, pass the turn back to player one.'),
    'prev_frame': (0, 16, -1, 'Step one frame backwards in a looping sixteen-frame animation.'),
    'advance_color': (0, 6, 1, 'Select the next palette index cyclically, starting at zero.'),
    'prior_quarter': (1, 4, -1, 'Go back one quarter, wrapping January to the last quarter.'),
}
HINTS = {
    'modulo': 'A verified cyclic repair used modulo. Normalize the starting offset before wrapping.',
    'conditional': 'A verified cyclic repair used a conditional expression. Advance normally except when crossing the boundary, then wrap to the other end.',
}


def strategy(receipt):
    if receipt.get('holdout_checks', 0) < 2:
        return None
    # Inspect only the added return line. No generated text becomes a hint.
    edits = [line[1:].strip().partition('#')[0] for line in receipt['patch'].splitlines()
             if line.startswith('+') and not line.startswith('+++')]
    if len(edits) != 1 or not edits[0].startswith('return'):
        return None
    if '%' in edits[0]:
        return 'modulo'
    if ' if ' in edits[0] and ' else ' in edits[0]:
        return 'conditional'
    return None


def fixture(repo, extra=None):
    extra = extra or {}
    if extra.keys() & (DEVELOPMENT.keys() | TRANSFER.keys()):
        raise ValueError('pilot overlaps evaluation tasks')
    git(repo, 'init', '-q', '--template=')
    tasks = []
    for name, (first, period, step, goal) in {**DEVELOPMENT, **TRANSFER, **extra}.items():
        module = 'clock.rules' if name == SEED else 'rotation.' + name
        source = module.replace('.', '/') + '.py'
        test, holdout = f'spec/test_{name}.py', f'independent/check_{name}.py'
        imports = f'from {module} import {name}\nimport unittest\n'
        values = range(first, first + period)
        pairs = [(x, values[(i + step) % period]) for i, x in enumerate(values)]
        x, y = pairs[-1 if step > 0 else 0]
        op = '+' if step > 0 else '-'
        for path in (source, test, holdout):
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
        (repo / source).write_text(f'def {name}(x):\n    return x {op} {abs(step)}\n', encoding='utf8')
        (repo / test).write_text(imports + 'class Tests(unittest.TestCase):\n    def test_value(self):\n'
                                 + f'        self.assertEqual({name}({x}), {y})\n', encoding='utf8')
        (repo / holdout).write_text(imports + 'class Checks(unittest.TestCase):\n    def test_domain(self):\n'
            + ''.join(f'        self.assertEqual({name}({a}),{b})\n' for a, b in pairs), encoding='utf8')
        tasks.append(dict(name=name, symbol=name, goal=goal, file=source, test=test, holdout=holdout))
    git(repo, 'add', '.')
    git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'cycles')
    return dict(root=str(repo), base=git(repo, 'rev-parse', 'HEAD'), tasks=tasks)


def measure(args, plan, task, db):
    cli = [CLI, '--db', db, '--json']
    command = cli + ['repair', task['name'], '--repo', plan['root'], '--plan-stdin',
                     '--model', args.model, '--port', str(args.port), '--attempts', '4',
                     '--max-output-tokens', '1024', '--timeout-secs', '45']
    start = time.monotonic()
    result = subprocess.run(command, input=json.dumps(plan), text=True, capture_output=True, timeout=65)
    elapsed = time.monotonic() - start
    status = json.loads(subprocess.check_output(cli + ['status'], timeout=10))
    run, = status['runs']
    usage = run['usage']
    passed = result.returncode == 0
    if (usage['unreported_calls'] or not 1 <= usage['calls'] <= 4
            or run['state'] != ('succeeded' if passed else 'failed')):
        raise ValueError('invalid accounting')
    if not passed and (result.stdout or usage['calls'] != 4
                       or result.stderr.strip() != 'catd: no verified repair within attempt budget'):
        raise ValueError('incomplete trial')
    receipt = json.loads(result.stdout) if passed else {}
    if passed and not (receipt['base'] == plan['base'] and receipt['file'] == task['file']
                       and receipt['test'] == task['test'] and receipt['attempts'] == usage['calls']
                       and receipt['tests'] == receipt['holdout_tests'] == receipt['baseline_failures'] == 1
                       and 1 <= receipt['holdout_checks'] <= receipt['candidate_checks'] <= usage['calls']
                       and isinstance(receipt['patch'], str) and receipt['patch'].strip()):
        raise ValueError('unverified result')
    return dict(task=task['name'], passed=passed, calls=usage['calls'], retries=usage['calls'] - 1,
                tokens=usage['input'] + usage['output'], seconds=round(elapsed, 3),
                holdout_checks=receipt.get('holdout_checks'),
                strategy=strategy(receipt) if task['name'] == SEED else None)


def qualifies(pairs):
    if not pairs or any(a['task'] != b['task'] or (a['passed'] and not b['passed']) for a, b in pairs):
        return False
    if any(b['passed'] and not a['passed'] for a, b in pairs):
        return True
    return (any(a['passed'] for a, b in pairs)
            and sum(b['tokens'] - a['tokens'] for a, b in pairs) < 0
            and sum(b['calls'] - a['calls'] for a, b in pairs) <= 0)


def paired(args, tmp, plan, task, label):
    control = measure(args, plan, task, tmp/(task['name'] + '-control'))
    guided = dict(task, goal=task['goal'] + ' ' + HINTS[label])
    treatment = dict(plan, tasks=[guided if t is task else t for t in plan['tasks']])
    return control, measure(args, treatment, guided, tmp/(task['name'] + '-guided'))


def experiment(args, tmp):
    repo = tmp / 'repo'
    repo.mkdir()
    return evaluate(args, tmp, fixture(repo))


def evaluate(args, tmp, plan):
    repo = Path(plan['root'])
    seed, *targets = plan['tasks']
    names = [task['name'] for task in plan['tasks']]
    if (seed['name'] != SEED or DEVELOPMENT.keys() & TRANSFER.keys()
            or len(names) != len(set(names)) or not (DEVELOPMENT.keys() | TRANSFER.keys()) <= set(names)):
        raise ValueError('invalid suite split')
    evidence = measure(args, plan, seed, tmp/'seed')
    # A successful holdout replay following a rejection qualifies for evaluation only.
    groups = {'development': [], 'transfer': []}
    if evidence['passed'] and evidence['strategy']:
        for task in targets:
            if task['name'] in DEVELOPMENT:
                group = 'development'
            elif task['name'] in TRANSFER:
                group = 'transfer'
            else:
                continue
            groups[group].append(paired(args, tmp, plan, task, evidence['strategy']))
    if git(repo, 'rev-parse', 'HEAD') != plan['base'] or git(repo, 'status', '--porcelain'):
        raise ValueError('fixture changed')
    return dict(model=args.model, seed=evidence, groups=groups,
                qualifies=all(qualifies(pairs) for pairs in groups.values()))


def arguments(description, *, parser=None):
    if parser is None:
        parser = argparse.ArgumentParser(description=description)
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', type=int, required=True)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535 or not args.model.strip():
        parser.error('invalid model or port')
    return args


if __name__ == '__main__':
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(experiment(args, Path(folder).resolve())))
