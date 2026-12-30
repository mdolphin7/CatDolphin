import json
import os
import subprocess
import tempfile
from pathlib import Path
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
        inputs = dict(local=['parcel_fee', 'storage_fee'], targets=reuse.HELD + reuse.NEGATIVE)
        result = reuse.comparison(seed, control, fallback, 4, 3, **inputs)
        self.assertEqual(result['outcomes'], ['kept', 'gained', 'lost', 'missed'])
        self.assertEqual(result['decision'], 'regression')
        self.assertEqual(result['token_delta'], 10)
        result = reuse.comparison(seed, control, dict(fallback, complete=False, unreported=1), 4, 3, **inputs)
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

    def test_exact_contract_uses_only_the_public_rule(self):
        task = reuse.HELD[0]
        self.assertTrue(reuse.matches(task))
        self.assertFalse(any(map(reuse.matches, reuse.NEGATIVE)))
        for index, value in [(2, 'DISCOUNT = 11 + 1'), (3, 'x < 0'), (4, 'x + DISCOUNT'),
                             (7, task[7] + ' Add one.'), (7, task[7].lower())]:
            changed = list(task)
            changed[index] = value
            self.assertFalse(reuse.matches(changed))
        with self.assertRaises(ValueError):
            reuse.run(None, exact=True, fallback=True)

    def test_local_probe_discards_output_if_finalization_fails(self):
        plan = dict(root='repo', tasks=[dict(name=reuse.HELD[0][0])])
        failed = subprocess.CompletedProcess([], 1, stdout='unusable', stderr='Discard output')
        with patch.object(subprocess, 'run', return_value=failed):
            with self.assertRaisesRegex(ValueError, 'did not finish'):
                reuse.local_probe(Path('tmp'), json.dumps(plan), reuse.HELD[:1])

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_patched_holdout_timeout_aborts_local_comparison(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']):
            tmp = Path(folder).resolve()
            repo = tmp/'repo'
            repo.mkdir()
            plan = retry.fixture(repo, reuse.HELD[:1])
            task = plan['tasks'][0]
            task['goal'] += ' Input x is a plain integer.'
            suite = repo/task['holdout']
            suite.write_text(suite.read_text() + 'import time\nif total(0) == 3: time.sleep(12)\n')
            retry.git(repo, 'add', '.')
            retry.git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'slow')
            plan['base'] = retry.git(repo, 'rev-parse', 'HEAD')
            with self.assertRaisesRegex(ValueError, 'did not finish'):
                reuse.local_probe(tmp, json.dumps(plan), reuse.HELD[:1])

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_exact_probes_do_not_contact_a_provider(self):
        base = reference_edits()
        actions = base[:4] + list(edits(reuse.EXTRA)) + base[4:] * 2
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                patch.object(reuse, 'model_server', side_effect=AssertionError('unexpected fixture')), \
                model_server(actions, requests=requests) as port:
            result = reuse.run(SimpleNamespace(model='fixture', port=port), exact=True)
        self.assertTrue(result['complete'] and result['probe']['expected'])
        self.assertEqual(result['probe']['model_calls'], 0)
        self.assertEqual(result['exact']['outcomes'], ['kept'] * 6)
        self.assertEqual((len(requests), result['model_calls'], result['reported_tokens']), (10, 10, 100))
        self.assertNotIn('independent/', json.dumps(requests))
        self.assertNotIn('patch', json.dumps(result))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_exact_preserves_fourth_attempt_and_counts_hidden_conflict_as_loss(self):
        # Same public contract but one hidden exception. The probe must still pass the independent suite.
        first, second = reuse.HELD
        changed = (*first[:6], lambda x: max(0, x - 11) + int(x > 30), first[7])
        base = reference_edits()
        base[2] = dict(line=3, replacement='return x - DISCOUNT + (x > 30) if x > DISCOUNT else 0')
        late = [{}, {}, {}] + base[4:]
        actions = base[:4] + list(edits(reuse.EXTRA)) + late + late
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                patch.object(reuse, 'HELD', (changed, second)), \
                patch.object(retry, 'measure', wraps=retry.measure) as measure, \
                model_server(actions, requests=requests) as port:
            result = reuse.run(SimpleNamespace(model='fixture', port=port), exact=True)
        self.assertTrue(result['complete'])
        self.assertFalse(result['probe']['expected'])
        self.assertEqual(result['probe']['verified'], 3)
        trial = result['exact']
        self.assertEqual(trial['decision'], 'regression')
        self.assertEqual(trial['outcomes'], ['lost'] + ['kept'] * 5)
        self.assertEqual((trial['control_calls'], trial['trial_calls'], trial['direct_tokens']), (9, 7, 50))
        self.assertEqual((len(requests), result['model_calls'], result['reported_tokens']), (16, 16, 160))
        self.assertEqual(result['probe']['model_calls'], 0)
        self.assertEqual(measure.call_count, 3)
        direct = measure.call_args.args
        self.assertEqual(direct[2:4], (['floor_fee', 'peak_fee'], 4))
        self.assertEqual(direct[4][direct[4].index('--timeout-secs') + 1], '45')
        self.assertNotIn('independent/', json.dumps(requests))
