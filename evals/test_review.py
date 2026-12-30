import json
import os
from types import SimpleNamespace
import unittest

from evals import review
from evals.fixture import model_server


class ContractReview(unittest.TestCase):
    def test_verdict_and_support_are_independent(self):
        row = dict(index=4, path='adapter.py', line=2, revision='head', side='after', changed=True, text='value')
        expected = {4: row}
        for key in row:
            bad = dict(row, **{key: None})
            result = review.score(dict(text='compatible', evidence=[bad]), 'compatible', expected)
            self.assertEqual(result, dict(correct=True, complete=False, supported=False))
        for text in ('incompatible', 'compatible or input mismatch', 'compatible.'):
            result = review.score(dict(text=text, evidence=[row]), 'compatible', expected)
            self.assertEqual(result, dict(correct=False, complete=True, supported=False))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
    def test_paired_review_checks_every_revision_and_ledger(self):
        read = dict(action='read', start=1)
        answer = dict(action='answer', text='INPUT MISMATCH', lines=[2, 4, 6, 8, 14, 16])
        requests = []
        with model_server([read, dict(read, start=9), answer, read, answer], requests=requests) as port:
            results = review.trial(SimpleNamespace(model='fixture', port=port), 'input mismatch',
                                   os.environ['CATD_REPAIR_BINARY'])
        self.assertEqual(len(requests), 5)
        for key, calls in [('full', 3), ('selected', 2)]:
            self.assertTrue(results[key]['supported'])
            self.assertEqual(results[key]['tokens'], calls * 10)
            self.assertEqual(results[key]['calls'], calls)
        self.assertIn('metrics.py', json.dumps(requests[:3]))
        self.assertNotIn('metrics.py', json.dumps(requests[3:]))
        for marker in ('dirty marker', 'withheld marker', 'test_private'):
            self.assertNotIn(marker, json.dumps(requests))
        self.assertNotIn('INPUT MISMATCH', json.dumps(results))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
    def test_rejected_turns_count_calls_and_preserve_unknown_usage(self):
        actions = [dict(action='read', start=1), dict(action='answer', text='unsupported', lines=[2])]
        with model_server(actions * 2, report_usage=False) as port:
            results = review.trial(SimpleNamespace(model='fixture', port=port), 'output mismatch',
                                   os.environ['CATD_REPAIR_BINARY'])
        for item in results.values():
            self.assertEqual(item['rejection'], 'missing_side')
            self.assertFalse(item['published'] or item['supported'])
            self.assertEqual((item['calls'], item['missing'], item['tokens']), (2, 2, None))
