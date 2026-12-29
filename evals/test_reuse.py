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
        self.assertNotIn('fallback', result)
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
                result = reuse.run(SimpleNamespace(model='fixture', port=port), fallback=True)
            self.assertIsNone(result['fallback'])
            self.assertFalse(result['recognized'])
            self.assertIsNone(result['probe'])
            self.assertEqual(result['complete'], known)
            if not known:
                self.assertFalse(result['complete'])
                self.assertEqual((result['unreported'], result['model_calls']), (6, 6))

    def test_fallback_detects_offsetting_losses_and_withholds_incomplete_comparisons(self):
        seed = dict(calls=3, tokens=80)
        control = dict(calls=7, tokens=100, passed=['parcel_fee', 'floor_fee'])
        fallback = dict(calls=2, tokens=30, passed=[], complete=True, unreported=0)
        result = reuse.comparison(seed, control, fallback, 4, 3)
        self.assertEqual(result['outcomes'], ['kept', 'gained', 'lost', 'missed'])
        self.assertEqual(result['decision'], 'regression')
        self.assertEqual(result['token_delta'], 10)
        result = reuse.comparison(seed, control, dict(fallback, complete=False, unreported=1), 4, 3)
        self.assertEqual((result['decision'], result['trial_calls']), ('incomplete', 6))
        self.assertIsNone(result['token_delta'])
        self.assertIsNone(result['outcomes'])

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_fallback_only_retries_conflicts_with_remaining_budget(self):
        actions = reference_edits() + [{}, {}, {}] + reference_edits()[-1:]
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                patch.object(retry, 'measure', wraps=retry.measure) as measure, \
                model_server(actions, requests=requests) as port:
            result = reuse.run(SimpleNamespace(model='fixture', port=port), fallback=True)
        self.assertTrue(result['complete'])
        self.assertEqual((len(requests), result['model_calls'], result['reported_tokens']), (10, 10, 100))
        self.assertEqual(result['probe']['attempts'], 4)
        trial = result['fallback']
        self.assertEqual(trial['outcomes'], ['kept', 'kept', 'lost', 'kept'])
        self.assertEqual((trial['decision'], trial['trial_tokens'], trial['token_delta']), ('regression', 60, 20))
        self.assertEqual((trial['control_calls'], trial['trial_calls']), (4, 6))
        calls = [call.args for call in measure.call_args_list]
        self.assertEqual(len({args[1] for args in calls}), 1)
        self.assertEqual(calls[-1][2], ['floor_fee', 'peak_fee'])
        self.assertEqual([(cap, opts[opts.index('--timeout-secs') + 1]) for _, _, _, cap, opts in calls],
                         [(4, '45'), (4, '45'), (1, '10'), (3, '35')])
        for marker in ('test_invisible', 'independent/', 'chain.'):
            self.assertNotIn(marker, json.dumps(requests))
