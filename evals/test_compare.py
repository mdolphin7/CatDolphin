import json
import subprocess
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from compare import probe, repair, summarize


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

    @patch('compare.http.client.HTTPConnection')
    def test_visible_text_excludes_role_and_reasoning(self, connection):
        response = connection.return_value.getresponse.return_value
        response.status = 200
        response.readline.side_effect = [
            b'data: {"choices":[{"delta":{"role":"assistant"}}]}',
            b'data: {"choices":[{"delta":{"reasoning_content":"work"}}]}',
            b'data: {"choices":[{"delta":{"content":"1"}}]}',
            b'data: {"timings":{"predicted_per_second":50}}', b'data: [DONE]']
        with patch('compare.time.monotonic', side_effect=[0, .01, .02, .03, .04, .05]):
            self.assertEqual(probe(1234, 'fixture'), dict(first_text_ms=40, decode_tokens_s=50))
        response.readline.side_effect = [b'']
        with self.assertRaises(RuntimeError):
            probe(1234, 'fixture')
        self.assertEqual(connection.return_value.close.call_count, 2)

    @patch('compare.subprocess.check_output')
    @patch('compare.subprocess.run')
    def test_repair_timeouts_preserve_usage_and_allow_next_task(self, run, status):
        args = SimpleNamespace(binary='catd', port=1234, model='fixture')
        for calls in (0, 1):
            totals = dict(calls=calls, input=7*calls, output=3*calls, unreported_calls=0)
            status.side_effect = [json.dumps(dict(totals=totals)),
                                  json.dumps(dict(totals=dict(totals, calls=1, input=10)))]
            receipt = json.dumps(dict(tests=1, baseline_failures=1, patch='patch'))
            run.side_effect = [None]*3 + [subprocess.TimeoutExpired('catd', 60)] + [None]*3 + [
                subprocess.CompletedProcess('catd', 0, receipt)]
            rows = [repair(args, name, 'x - 1', [(1, 2)]) for name in ('a', 'b')]
            self.assertEqual(rows[0]['exit_code'], 124)
            self.assertEqual(rows[0]['tokens'], 10*calls)
            self.assertFalse(rows[0]['passed'])
            self.assertTrue(rows[1]['passed'])
            self.assertIsNone(summarize(rows)['tokens_per_success'])
