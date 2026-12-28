import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import patch

from evals import pilot


class PilotTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.args = SimpleNamespace(model='fixture', port=12000)
        self.repo = self.tmp/'repo'
        self.repo.mkdir()
        self.plan = pilot.exp.fixture(self.repo, pilot.PILOT)
        self.runner = pilot.Pilot()

    def qualify(self):
        def measure(args, plan, task, db):
            name = task['name']
            self.assertNotIn(name, pilot.PILOT)
            if name == pilot.exp.SEED:
                return dict(passed=True, strategy='conditional')
            guided = task['goal'].endswith(pilot.exp.HINTS['conditional'])
            return dict(task=name, passed=True, calls=1, tokens=2 if guided else 3)
        with patch.object(pilot.exp, 'measure', side_effect=measure):
            result = self.runner.qualify(self.args, self.tmp, self.plan)
        self.assertTrue(result['qualifies'])

    def apply(self, plan=None, args=None):
        return self.runner.apply(args or self.args, self.tmp, plan or self.plan)

    def test_no_scope_transfer_or_replay(self):
        for plan, args in [
            (dict(self.plan, base='stale'), None),
            (dict(self.plan, root=str(self.tmp)), None),
            (None, SimpleNamespace(model='other', port=12000)),
            (None, SimpleNamespace(model='fixture', port=12001)),
        ]:
            self.qualify()
            with self.assertRaises(ValueError), patch.object(pilot.exp, 'paired') as pair:
                self.apply(plan, args)
            pair.assert_not_called()
            self.assertEqual(self.apply()['decision'], 'not_qualified')
        self.qualify()
        changed = json.loads(json.dumps(self.plan))
        changed['tasks'][-1]['goal'] = 'other goal'
        with self.assertRaises(ValueError):
            self.apply(changed)
        self.qualify()
        with patch.dict(pilot.exp.HINTS, conditional='other hint'), self.assertRaises(ValueError):
            self.apply()

    def test_live_head_change_blocks_use(self):
        self.qualify()
        pilot.exp.git(self.repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid',
                      'commit', '--allow-empty', '-qm', 'next')
        with self.assertRaises(ValueError):
            self.apply()

    def test_clear_restart_and_failed_qualification(self):
        self.qualify()
        self.assertEqual(pilot.Pilot().apply(self.args, self.tmp, self.plan)['decision'], 'not_qualified')
        self.runner.clear()
        self.assertEqual(self.apply()['decision'], 'not_qualified')
        self.qualify()
        with patch.object(pilot.exp, 'measure', return_value=dict(passed=False)):
            report = self.runner.qualify(self.args, self.tmp, self.plan)
        self.assertFalse(report['qualifies'])
        self.assertEqual(self.apply()['pairs'], [])

    def test_stop_on_first_regression_or_error(self):
        self.qualify()
        with patch.object(pilot.exp, 'paired', return_value=(dict(passed=True), dict(passed=False))) as pair:
            self.assertEqual(self.apply()['decision'], 'rolled_back')
            pair.assert_called_once()
        self.assertEqual(self.apply()['decision'], 'not_qualified')
        self.qualify()
        with patch.object(pilot.exp, 'paired', side_effect=ValueError), self.assertRaises(ValueError):
            self.apply()
        self.assertEqual(self.apply()['decision'], 'not_qualified')

    def test_only_new_tasks_receive_catalog_hint_and_grant_expires(self):
        self.qualify()
        def measure(args, plan, task, db):
            self.assertIn(task['name'], pilot.PILOT)
            guided = task['goal'].endswith(pilot.exp.HINTS['conditional'])
            return dict(task=task['name'], passed=guided, calls=1, tokens=10)
        with patch.object(pilot.exp, 'measure', side_effect=measure):
            result = self.apply()
        self.assertEqual(result['decision'], 'benefit')
        self.assertEqual(len(result['pairs']), len(pilot.PILOT))
        self.assertEqual(self.apply()['decision'], 'not_qualified')

    def test_requalification_uses_fresh_ledgers_for_both_phases(self):
        seen = []
        def measure(args, plan, task, db):
            with db.open('a+') as ledger:
                ledger.write('run\n')
                ledger.seek(0)
                self.assertEqual(len(ledger.readlines()), 1)
            seen.append(db)
            if task['name'] == pilot.exp.SEED:
                return dict(passed=True, strategy='conditional')
            return dict(task=task['name'], passed=True, calls=1,
                        tokens=1 if task['goal'].endswith(pilot.exp.HINTS['conditional']) else 2)

        with patch.object(pilot.exp, 'measure', side_effect=measure):
            for _ in range(2):
                self.runner.qualify(self.args, self.tmp, self.plan)
                self.assertEqual(self.apply()['decision'], 'benefit')
        self.assertEqual(len(seen), 50)
        self.assertEqual(len(set(seen)), len(seen))
        self.assertFalse(any(db.exists() for db in seen))
