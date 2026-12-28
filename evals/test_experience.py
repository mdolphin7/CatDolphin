import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import experience as exp
from evals.fixture import model_server


class TransferTest(unittest.TestCase):
    def test_strategy_requires_recovery_and_only_emits_a_fixed_label(self):
        receipt = dict(holdout_checks=1, patch='+++ b/foo.py\n+    return x % 5\n')
        self.assertIsNone(exp.strategy(receipt))
        self.assertEqual(exp.strategy(dict(receipt, holdout_checks=2)), 'modulo')
        for line, expected in [('x if x else 2', 'conditional'), ('x # %', None), ('x + 1', None)]:
            self.assertEqual(exp.strategy(dict(holdout_checks=2, patch='+    return '+line)), expected)

    def test_no_trade_of_one_solved_task_for_other_wins(self):
        win = dict(task='a', passed=True, calls=2, tokens=150)
        loss = dict(win, passed=False, calls=4, tokens=600)
        self.assertFalse(exp.qualifies([]))
        self.assertFalse(exp.qualifies([(win, loss), (loss, win), (loss, win)]))
        self.assertFalse(exp.qualifies([(loss, dict(win, task='b'))]))
        self.assertFalse(exp.qualifies([(win, win)]))
        self.assertFalse(exp.qualifies([(win, dict(win, calls=3, tokens=120))]))
        self.assertFalse(exp.qualifies([(loss, dict(loss, tokens=50))]))
        self.assertTrue(exp.qualifies([(win, dict(win, tokens=120))]))
        self.assertTrue(exp.qualifies([(loss, win)]))

    @patch('evals.experience.measure')
    def test_confirm_separately_and_keep_the_operator_plan_unchanged(self, measure):
        plans = []
        def grade(args, plan, task, db):
            plans.append(plan)
            if task['name'] == exp.SEED:
                return dict(passed=True, strategy='conditional')
            guided = task['goal'].endswith(exp.HINTS['conditional'])
            return dict(task=task['name'], passed=guided and task['name'] in exp.DEVELOPMENT,
                        tokens=10, calls=1)
        measure.side_effect = grade
        with tempfile.TemporaryDirectory() as tmp:
            report = exp.experiment(SimpleNamespace(model='fixture'), Path(tmp).resolve())
        self.assertTrue(exp.qualifies(report['groups']['development']))
        self.assertFalse(report['qualifies'])
        original = plans[0]
        self.assertNotIn(exp.HINTS['conditional'], json.dumps(original))
        for plan in plans[2::2]:
            self.assertEqual(plan['root'], original['root'])
            self.assertEqual(plan['base'], original['base'])
            changes = [(a, b) for a, b in zip(original['tasks'], plan['tasks']) if a != b]
            (a, b), = changes
            self.assertEqual(b, dict(a, goal=a['goal']+' '+exp.HINTS['conditional']))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_recovered_seed_and_missing_usage(self):
        actions = [dict(line=2, replacement=edit) for edit in ['return 0', 'return (x + 1) % 24']]
        with tempfile.TemporaryDirectory() as tmp, patch.object(exp, 'CLI', os.environ['CATD_REPAIR_BINARY']):
            root = Path(tmp).resolve()
            repo = root / "repo"
            repo.mkdir()
            plan = exp.fixture(repo)
            with model_server(actions) as port:
                row = exp.measure(SimpleNamespace(model='fixture', port=port), plan, plan['tasks'][0], root/'success.db')
            self.assertEqual(row['strategy'], 'modulo')
            self.assertEqual(row['retries'], 1)
            self.assertNotIn('return', json.dumps(row))
            with model_server(actions[1:], report_usage=False) as port, self.assertRaises(ValueError):
                exp.measure(SimpleNamespace(model='fixture', port=port), plan, plan['tasks'][0], root/'missing.db')
