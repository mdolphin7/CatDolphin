"""Qualify and try a bounded repair hint within one generated project."""
import hashlib
import json
from pathlib import Path
import tempfile

from evals import experience as exp


PILOT = {
    'prior_turn': (0, 10, -1, 'Return the preceding turn in a loop of ten numbered from zero.'),
    'next_season': (1, 4, 1, 'Move to the next season numbered one to four, wrapping to one.'),
    'prev_slot': (0, 12, -1, 'Decrement a zero-based slot with wraparound for twelve slots.'),
    'cycle_forward': (0, 8, 2, 'Advance by two positions in an eight-element ring.'),
}


def scope(args, plan):
    binding = ['cyclic-v1', args.model, args.port, plan, exp.HINTS]
    return hashlib.sha256(json.dumps(binding, sort_keys=True).encode()).hexdigest()


class Pilot:
    # Only fresh measurements can populate this process-local slot.
    def __init__(self):
        self._lesson = None

    def clear(self):
        self._lesson = None

    def qualify(self, args, tmp, plan):
        self.clear()
        binding = scope(args, plan)
        with tempfile.TemporaryDirectory(dir=tmp) as folder:
            report = exp.evaluate(args, Path(folder), plan)
        if report['qualifies']:
            self._lesson = (binding, report['seed']['strategy'])
        return report

    def apply(self, args, tmp, plan):
        if self._lesson is None:
            return dict(decision='not_qualified', pairs=[])
        binding, label = self._lesson
        # Consume the grant before doing any work, including scope validation.
        self.clear()
        pairs = []
        repo = Path(plan['root'])
        for task in plan['tasks']:
            if task['name'] not in PILOT:
                continue
            if (scope(args, plan) != binding or str(repo.resolve()) != plan['root']
                    or exp.git(repo, 'rev-parse', 'HEAD') != plan['base']):
                raise ValueError('pilot scope changed')
            with tempfile.TemporaryDirectory(dir=tmp) as folder:
                control, guided = exp.paired(args, Path(folder), plan, task, label)
            pairs.append((control, guided))
            if control['passed'] and not guided['passed']:
                return dict(decision='rolled_back', pairs=pairs)
        if len(pairs) != len(PILOT):
            raise ValueError('incomplete pilot')
        return dict(decision='benefit' if exp.qualifies(pairs) else 'no_gain', pairs=pairs)


def run(args, tmp):
    repo = tmp / 'repo'
    repo.mkdir()
    plan = exp.fixture(repo, PILOT)
    pilot = Pilot()
    report = pilot.qualify(args, tmp, plan)
    report['pilot'] = pilot.apply(args, tmp, plan)
    if exp.git(repo, 'rev-parse', 'HEAD') != plan['base'] or exp.git(repo, 'status', '--porcelain'):
        raise ValueError('fixture changed')
    return report


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        print(json.dumps(run(exp.arguments(__doc__), Path(folder).resolve())))
