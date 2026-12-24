import unittest
from unittest.mock import patch

from compare import probe, summarize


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
