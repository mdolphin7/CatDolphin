import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import retry
from evals.fixture import model_server


class RetryTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.args = SimpleNamespace(model='fixture', port=1)

    def test_no_trade_of_successes_or_higher_per_task_cost(self):
        control = dict(complete=True, passed=['a'], tokens=30, calls=3,
                       costs={'a': dict(tokens=10, calls=1), 'b': dict(tokens=20, calls=2)})
        reduced = dict(control, tokens=20, calls=2,
                       costs={'a': dict(tokens=10, calls=1), 'b': dict(tokens=10, calls=1)})
        self.assertEqual(retry.decide(control, reduced), 'observed_gain')
        self.assertEqual(retry.decide(control, dict(reduced, passed=['b'])), 'regression')
        self.assertEqual(retry.decide(control, dict(reduced, complete=False)), 'incomplete')
        self.assertEqual(retry.decide(dict(control, passed=[]), reduced), 'no_control_success')
        self.assertEqual(retry.decide(control, control), 'no_gain')
        reduced['costs']['a']['tokens'] += 1
        reduced['tokens'] += 1
        self.assertEqual(retry.decide(control, reduced), 'cost_regression')
        with self.assertRaises(ValueError):
            retry.decide(control, dict(reduced, costs={}))

    def test_no_validation_after_zero_success_or_no_savings(self):
        for passed, saved in [([], 10), (['billing_ticks'], 0)]:
            with tempfile.TemporaryDirectory() as folder:
                training = dict(complete=True, passed=passed, tokens=100)
                rows = [dict(attempts=2, lost_successes=0, skipped_reported_tokens=saved)]
                with patch.object(retry, 'measure', return_value=(training, rows)) as measure:
                    report = retry.run(self.args, Path(folder).resolve())
                measure.assert_called_once()
                self.assertEqual(report['decision'], 'not_qualified')
                self.assertIsNone(report['candidate'])
                self.assertIsNone(report['paired_tokens_saved'])

    def test_no_control_evidence_stops_before_limited_run(self):
        for complete in [True, False]:
            train = dict(complete=True, passed=['billing_ticks'], tokens=200)
            control = dict(complete=complete, passed=[], tokens=120)
            rows = [dict(attempts=2, lost_successes=0, skipped_reported_tokens=10)]
            with tempfile.TemporaryDirectory() as folder, patch.object(
                    retry, 'measure', side_effect=[(train, rows), (control, [])]) as measure:
                report = retry.run(self.args, Path(folder).resolve())
            self.assertEqual(report['decision'], 'no_control_success' if complete else 'incomplete')
            self.assertEqual(report['total_reported_tokens'], 320)
            first, second = measure.call_args_list
            self.assertEqual(first.args[1], second.args[1])
            self.assertEqual(first.args[3:], second.args[3:])
            self.assertTrue(set(first.args[2]).isdisjoint(second.args[2]))

    def test_overlapping_tasks_and_dirty_project_stop_before_inference(self):
        with patch.object(retry, 'HELD_OUT', retry.TRAIN), self.assertRaises(ValueError):
            retry.run(self.args, self.tmp)
        repo = self.tmp/'repo'
        (repo/'untracked').write_text('fixture')
        plan = dict(root=str(repo), base=retry.git(repo, 'rev-parse', 'HEAD'))
        with self.assertRaisesRegex(ValueError, 'fixture changed'):
            retry.measure([], json.dumps(plan), [], 4, ())
        (repo/'untracked').unlink()
        with self.assertRaisesRegex(ValueError, 'fixture changed'):
            retry.measure([], json.dumps(dict(plan, base='stale')), [], 4, ())

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_fourth_attempt_success_blocks_promotion(self):
        def edit(expr):
            return dict(line=8, replacement='return ' + expr)

        # Training has one third-attempt recovery and one exhausted task.
        training = [{}, {}, edit('(x + WINDOW - 1) // WINDOW')] + [{}]*4 + [
            edit('(x + 3) % COUNT'), edit('x * 3 if x * 3 <= MAXIMUM else MAXIMUM')]
        retained = [edit('SEATS - x'), edit('(x + 2) % ZONES'), edit('(x + SLOTS - 1) // SLOTS')]
        control = [{}, {}, {}, edit('x * RATE')] + retained
        limited = [{}, {}, {}] + retained
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), model_server(
                training + control + limited, requests=requests) as port:
            self.args.port = port
            report = retry.run(self.args, self.tmp)
        self.assertEqual(report['decision'], 'regression')
        self.assertEqual(report['candidate'], 3)
        self.assertEqual(report['paired_tokens_saved'], 10)
        self.assertEqual(report['total_reported_tokens'], 220)
        self.assertEqual(report['qualification_tokens'], 160)
        self.assertEqual(len(requests), 22)
        for marker in ['test_invisible', 'independent/', 'chain.']:
            self.assertNotIn(marker, json.dumps(requests) + json.dumps(report))
        self.assertNotIn('patch', json.dumps(report))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_unknown_usage_is_not_savings(self):
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), model_server(
                [{}]*4, report_usage=False) as port:
            self.args.port = port
            report = retry.run(self.args, self.tmp)
        self.assertEqual(report['decision'], 'incomplete')
        self.assertEqual(report['batches']['training']['unreported'], 4)
        self.assertIsNone(report['paired_tokens_saved'])
