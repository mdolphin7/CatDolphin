import json
import os
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import retry, reuse
from evals.fixture import model_server


def edits(cases):
    for case in cases:
        unit = case[2].split()[0]
        yield dict(line=3, replacement=f'return 0 if x - {unit} < 0 else x - {unit}')


def reference_edits():
    return list(edits(reuse.SEEDS + reuse.HELD)) + [
        dict(line=3, replacement='return 1 if x <= OFFSET else x - OFFSET'),
        dict(line=3, replacement='return 0 if x < BASE else x - BASE + (x > 30)')]


class ReuseTest(unittest.TestCase):
    def test_only_verified_exact_forms_match(self):
        def match(text, outcome='verified'):
            return reuse.recognizes('FREE', ([outcome], dict(patch='+++ b/sample.py\n+    return ' + text)))

        self.assertTrue(match('x - FREE if x >= FREE else 0'))
        self.assertTrue(match('0 if x - FREE <= 0 else x - FREE'))
        self.assertFalse(match('x - FREE if x >= FREE else 0', 'independent_failed'))
        for text in ['x - FREE if x >= FREE else 1', '0 if x > FREE else x - FREE',
                     'x - OTHER if x >= OTHER else 0', '0 if x < FREE else x - FREE\n+    return 0']:
            self.assertFalse(match(text))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_project_local_probe_rejects_visible_and_private_conflicts(self):
        actions = reference_edits()
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), model_server(actions, requests=requests) as port:
            result = reuse.run(SimpleNamespace(model='fixture', port=port))
        self.assertTrue(result['complete'] and result['recognized'] and result['probe']['expected'])
        self.assertEqual((result['model_calls'], len(requests), result['reported_tokens']), (6, 6, 60))
        self.assertEqual((result['seed_tokens'], result['control_tokens']), (20, 40))
        self.assertEqual((result['probe']['attempts'], result['probe']['verified'], result['probe']['false_matches']),
                         (4, 2, 0))
        for marker in ('test_invisible', 'independent/', 'chain.'):
            self.assertNotIn(marker, json.dumps(requests))
        for marker in ('patch', 'return ', 'REBATE', 'day_pass', '.py', 'fixture'):
            self.assertNotIn(marker, json.dumps(result))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_no_activation_after_unrecognized_seed_or_missing_usage(self):
        actions = reference_edits()
        actions[0]['replacement'] = 'return (x - REBATE) if x > REBATE else 0'
        for known in (True, False):
            with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                    model_server(actions, completion_tokens=512, report_usage=known) as port:
                result = reuse.run(SimpleNamespace(model='fixture', port=port))
            self.assertFalse(result['recognized'])
            self.assertIsNone(result['probe'])
            self.assertEqual(result['complete'], known)
            if not known:
                self.assertFalse(result['complete'])
                self.assertEqual((result['unreported'], result['model_calls']), (6, 6))
