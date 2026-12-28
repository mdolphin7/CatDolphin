from evals.fixture import model_server
import json
import os
import subprocess
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from compare import main, probe, repair, summarize, timed_probe


class Comparison(unittest.TestCase):
    def test_failed_work_counts_toward_the_cost_of_success(self):
        row = dict(case='lookup', passed=False, seconds=1, exit_code=0, responses=2,
                   missing=0, tokens=100, exact=False, cited=True)
        repair = dict(case='increment', passed=True, seconds=2, exit_code=0, responses=2,
                      missing=0, tokens=300)
        result = summarize([row, repair])
        self.assertEqual(result['completed_lookups'], 1)
        self.assertEqual(result['correct_citations'], 1)
        self.assertEqual(result['supported_answers'], 0)
        self.assertEqual(result['recovered_repairs'], 1)
        self.assertEqual(result['tokens_per_success'], 400)
        self.assertIsNone(summarize([row])['tokens_per_success'])
        for change in [dict(missing=1), dict(responses=0)]:
            self.assertIsNone(summarize([dict(row, **change), repair])['tokens_per_success'])

    @patch('builtins.print')
    @patch('compare.repair')
    def test_repair_suites_are_separate_and_skip_model_probes(self, run, emit):
        run.return_value = dict(passed=True, seconds=1, exit_code=0, responses=2,
                                missing=0, tokens=100)
        groups = []
        for suite in ('development', 'transfer'):
            run.reset_mock()
            with patch('sys.argv', ['compare.py', '--port', '1234', '--model', 'fixture',
                                    '--repair-suite', suite]), patch('compare.timed_probe') as probe:
                main()
                probe.assert_not_called()
            groups.append({call.args[1] for call in run.call_args_list})
            report = json.loads(emit.call_args.args[0])
            self.assertEqual(report['suite'], suite)
            self.assertEqual(report['summary']['recovered_repairs'], 6)
        self.assertTrue(groups[0].isdisjoint(groups[1]))

    @patch('compare.http.client.HTTPConnection')
    def test_visible_text_excludes_role_and_reasoning(self, connection):
        response = connection.return_value.getresponse.return_value
        response.status = 200
        response.readline.side_effect = [
            b'data: {"choices":[{"delta":{"role":"assistant"}}]}',
            b'data: {"choices":[{"delta":{"reasoning_content":"work"}}]}',
            b'data: {"choices":[{"delta":{"content":"1"}}]}',
            b'data: {"timings":{"predicted_per_second":50}}', b'data: [DONE]']
        with patch('compare.time.monotonic', side_effect=[0, .01, .02, .03, .04, .05, .06]):
            self.assertEqual(probe(1234, 'fixture'), dict(first_text_ms=40, decode_tokens_s=50))
        response.readline.side_effect = [b'']
        with self.assertRaises(RuntimeError):
            probe(1234, 'fixture')
        self.assertEqual(connection.return_value.close.call_count, 2)
        response.readline.side_effect = [b'data: [DONE]']
        with patch('compare.time.monotonic', side_effect=[0, 46]), self.assertRaises(RuntimeError):
            probe(1234, 'fixture')

    @patch('compare.subprocess.check_output', side_effect=subprocess.TimeoutExpired('probe', 45))
    def test_probe_has_a_process_deadline(self, output):
        self.assertEqual(timed_probe(1234, 'fixture')['error'], 'timeout')
        self.assertEqual(output.call_args.kwargs['timeout'], 45)

    @patch('sys.argv', ['compare.py', '--port', '1234', '--model', 'fixture'])
    @patch('builtins.print')
    @patch('compare.evaluate')
    @patch('compare.subprocess.check_output', side_effect=subprocess.CalledProcessError(1, 'probe'))
    def test_probe_failures_preserve_lookup_report(self, output, evaluate, emit):
        evaluate.return_value = dict(passed=True, seconds=1, exit_code=0, responses=2,
                                     missing=0, tokens=100, cited=True)
        main()
        report = json.loads(emit.call_args.args[0])
        self.assertEqual(output.call_count, 3)
        self.assertEqual([p['error'] for p in report['probes']], ['probe_failed'] * 3)
        self.assertEqual(report['summary']['supported_answers'], 8)

    @patch('compare.subprocess.check_output')
    @patch('compare.subprocess.run')
    def test_repair_timeouts_preserve_usage_and_allow_next_task(self, run, status):
        args = SimpleNamespace(binary='catd', port=1234, model='fixture')
        for calls in (0, 1):
            totals = dict(calls=calls, input=7*calls, output=3*calls, unreported_calls=0)
            status.side_effect = [json.dumps(dict(totals=totals)),
                                  json.dumps(dict(totals=dict(totals, calls=1, input=10)))]
            receipt = json.dumps(dict(file='sample.py', test='test_sample.py', attempts=1,
                                      tests=1, baseline_failures=1, patch='patch'))
            run.side_effect = [None]*3 + [subprocess.TimeoutExpired('catd', 60)] + [None]*3 + [
                subprocess.CompletedProcess('catd', 0, receipt)]
            rows = [repair(args, name, 'x - 1', [(1, 2)]) for name in ('a', 'b')]
            self.assertEqual(rows[0]['exit_code'], 124)
            self.assertEqual(rows[0]['tokens'], 10*calls)
            self.assertFalse(rows[0]['passed'])
            self.assertTrue(rows[1]['passed'])
            self.assertIsNone(summarize(rows)['tokens_per_success'])

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires a repair-capable CLI and sandbox')
    def test_real_repair_cli_reconciles_two_attempts_with_the_ledger(self):
        edits = [dict(line=2, replacement=value) for value in ('return x + 2', 'return x + 1')]
        with model_server(edits) as port:
            args = SimpleNamespace(binary=os.environ['CATD_REPAIR_BINARY'], port=port, model='fixture')
            row = repair(args, 'increment', 'x - 1', [(1, 2), (-2, -1), (0, 1)])
        self.assertTrue(row['passed'])
        self.assertEqual(row['tokens'], 20)
        self.assertEqual(summarize([row])['recovered_repairs'], 1)
