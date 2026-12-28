import json
import os
import subprocess
import unittest
from unittest.mock import patch

from evals.fixture import model_server
from project import TEST, approved, main, trial


class ProjectTrial(unittest.TestCase):
    def test_only_one_reviewed_pair_at_the_original_commit_is_eligible(self):
        pair = dict(file='clock/rules.py', test=TEST)
        lookup = dict(base='approved', candidates=[pair], candidates_truncated=False)
        self.assertTrue(approved(lookup, 'approved', pair['file']))
        for change in [dict(base='stale'), dict(candidates=[]), dict(candidates=[pair, pair]),
                       dict(candidates_truncated=True), dict(candidates=[dict(pair, file='archive/decoy.py')]),
                       dict(candidates=[dict(pair, test='another.py')])]:
            self.assertFalse(approved(dict(lookup, **change), 'approved', pair['file']))

    @patch('project.subprocess.run')
    @patch('project.subprocess.check_output')
    @patch('project.fixture', return_value=('clock/rules.py', 'current'))
    def test_unapproved_lookup_stops_before_repair(self, fixture, lookup, run):
        lookup.return_value = json.dumps(dict(base='old', candidates=[], candidates_truncated=False))
        row = trial('next_hour', 'fixture', 1)
        self.assertFalse(row['passed'])
        run.assert_not_called()

    @patch('sys.argv', ['project.py', '--task', 'all', '--model', 'fixture'])
    @patch('builtins.print')
    @patch('project.trial')
    def test_failure_is_visible_and_remaining_cases_still_run(self, run, emit):
        run.side_effect = [subprocess.TimeoutExpired('catd', 15), dict(passed=False), dict(passed=True)]
        self.assertEqual(main(), 1)
        rows = [json.loads(call.args[0]) for call in emit.call_args_list]
        self.assertEqual([r['passed'] for r in rows], [False, False, True])
        self.assertEqual(rows[0]['error'], 'TimeoutExpired')

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires the sandbox and CLI')
    def test_holdout_rejects_shortcut_and_only_verified_patch_is_published(self):
        shortcut = dict(line=2, replacement='return x if x != 23 else 0')
        correct = dict(line=2, replacement='return (x + 1) % 24')
        for actions, passed in [([shortcut, correct], True), ([shortcut] * 4, False)]:
            with model_server(actions) as port:
                row = trial('next_hour', 'fixture', port, os.environ['CATD_REPAIR_BINARY'])
            self.assertEqual(row['passed'], passed)
            self.assertEqual(row['calls'], len(actions))
            self.assertEqual(row['usage']['output'], 3 * len(actions))
            if passed:
                self.assertEqual(row['holdout_inputs'], 24)
                self.assertIn('+    return (x + 1) % 24', row['patch'])
            else:
                self.assertIsNone(row['patch'])

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires the sandbox and CLI')
    def test_unreported_usage_withholds_an_otherwise_correct_patch(self):
        correct = dict(line=2, replacement='return (x + 1) % 24')
        with model_server([correct], report_usage=False) as port:
            row = trial('next_hour', 'fixture', port, os.environ['CATD_REPAIR_BINARY'])
        self.assertEqual(row['exit_code'], 0)
        self.assertEqual(row['usage']['unreported_calls'], 1)
        self.assertFalse(row['passed'])
        self.assertIsNone(row['patch'])
