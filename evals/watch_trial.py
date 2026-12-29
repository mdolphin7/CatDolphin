"""Fixed, disposable two-file fixture for the watched repair trial."""
from evals.retry import TRAIN, fixture, git

TASKS = ('billing_ticks', 'later_slot')


def trial(repo):
    repo.mkdir()
    cases = [case for case in TRAIN if case[0] in TASKS]
    return pair_plan(repo, fixture(repo, cases), 2)


def pair_plan(repo, plan, expected, extra=''):
    (repo/'policy/shared.py').write_text('WINDOW = 11\nCOUNT = 8\n')
    (repo/'workflow.py').write_text('from account.time import billing_ticks\n'
        'from schedule.slot import later_slot\ndef combined(): return billing_ticks(12) + later_slot(5)\n')
    (repo/'combined.py').write_text('from workflow import combined\nimport unittest\n'
        'class Combined(unittest.TestCase):\n    def test_private(self):\n'
        f'        self.assertEqual(combined(), {expected})\n' + extra)
    return commit_pair(repo, plan, list(TASKS))


def commit_pair(repo, plan, names):
    for task in plan['tasks']:
        if task['name'] in names:
            source = repo/task['file']
            source.write_text(source.read_text().replace('policy.' + task['name'], 'policy.shared'))
            task['shared_modules'] = ['policy/shared.py']
    git(repo, 'add', '.')
    git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'pair')
    plan['base'] = git(repo, 'rev-parse', 'HEAD')
    plan['integration'] = dict(tasks=names, test='combined.py', shared_modules=['policy/shared.py'],
                               private_modules=['workflow.py'])
    return plan
