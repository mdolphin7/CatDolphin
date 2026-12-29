import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import facts, retry
from evals.fixture import model_server


class FactsTest(unittest.TestCase):
    def test_only_goal_changes_and_all_calls_count(self):
        args = SimpleNamespace(model='fixture', port=1234)
        result = dict(complete=True, passed=[], tokens=10, calls=1, unreported=0)
        gap = dict(result, complete=False, incomplete_tasks=['paid_pages'], unreported=1)
        with patch.object(retry, 'measure', side_effect=[(r, []) for r in (result, result, result, gap)]) as measure:
            report = facts.run(args)
        self.assertFalse(report['complete'])
        self.assertIsNone(report['groups']['held']['token_delta'])
        self.assertEqual((report['actual_calls'], report['reported_tokens']), (5, 40))
        for i, cases in [(0, retry.TRAIN), (2, facts.HELD)]:
            left, right = [call.args for call in measure.call_args_list[i:i+2]]
            self.assertNotEqual(left[0][-1], right[0][-1])
            self.assertEqual(left[2:], right[2:])
            plan = json.loads(left[1])
            for task, case in zip(plan['tasks'], cases):
                task['goal'] += ' Public policy: ' + case[2] + '.'
            self.assertEqual(plan, json.loads(right[1]))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_regression_and_prompt_boundaries(self):
        edit = dict(line=3, replacement='return x - FREE if x > FREE else 0')
        days = dict(line=3, replacement='return (x + HOURS - 1) // HOURS if x else 1')
        requests = []
        with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                model_server([edit, {}, {}, {}, {}, days], requests=requests, completion_tokens=512) as port:
            group = facts.pair(SimpleNamespace(model='fixture', port=port), Path(tmp).resolve(), facts.HELD[:2])
        self.assertEqual(group['lost'], ['paid_pages'])
        self.assertEqual(group['gained'], ['rental_days'])
        self.assertEqual(group['token_delta'], 0)
        self.assertNotIn('FREE = 6', json.dumps(requests[0]))
        self.assertIn('Public policy: FREE = 6.', json.dumps(requests[3]))
        for marker in ['test_invisible', 'independent/', 'chain.', tmp]:
            self.assertNotIn(marker, json.dumps(requests) + json.dumps(group))
        for marker in ['patch', 'return ', 'FREE', '.py', 'fixture']:
            self.assertNotIn(marker, json.dumps(group))
