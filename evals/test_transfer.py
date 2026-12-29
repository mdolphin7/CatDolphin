import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import retry, transfer
from evals.fixture import model_server


class TransferTest(unittest.TestCase):
    def test_same_count_can_hide_a_loss(self):
        before = dict(complete=True, passed=['first'], tokens=100)
        after = dict(complete=True, passed=['second'], tokens=90)
        self.assertEqual(transfer.compare(before, after), dict(lost=['first'], gained=['second'], token_delta=-10))
        unknown = dict(after, complete=False, incomplete_tasks=['first', 'second'])
        self.assertEqual(transfer.compare(before, unknown), dict(lost=[], gained=[], token_delta=None))

    def test_unrelated_missing_usage_preserves_confirmed_loss(self):
        before = dict(complete=True, passed=['first', 'other'], tokens=100)
        after = dict(complete=True, passed=[], tokens=90)
        incomplete = dict(complete=False, incomplete_tasks=['other'])
        for control, hinted in [(dict(before, **incomplete), after), (before, dict(after, **incomplete))]:
            self.assertEqual(transfer.compare(control, hinted),
                             dict(lost=['first'], gained=[], token_delta=None))

    def test_only_a_recognized_verified_seed_can_qualify(self):
        edit = '+    return (x + DAYS - 1) // DAYS'
        for outcome, line, expected in [('verified', edit, True), ('independent', edit, False),
                                        ('verified', edit + '\n+    return 1', False),
                                        ('verified', edit.replace('DAYS', 'OTHER'), False)]:
            evidence = {'started_weeks': ([outcome], dict(patch=line)), 'bin_total': ([], None)}
            self.assertEqual(transfer.qualifies(evidence), expected)

    def test_projects_are_independent_and_unqualified_seeds_skip_both_hints(self):
        roots = set()

        def measure(cli, frozen, names, cap, options, evidence):
            plan = json.loads(frozen)
            roots.add(plan['root'])
            self.assertEqual(cap, 4)
            if evidence is not None:
                evidence.update({name: (['verified'], dict(patch='+    return (x + DAYS - 1) // DAYS'))
                                 for name in names} if len(roots) == 1 else {name: ([], None) for name in names})
            hinted = transfer.HINT in frozen
            self.assertEqual(hinted, len(roots) == 1 and str(cli[-1]).endswith('_hint'))
            self.assertNotIn('return (x + DAYS', frozen)
            return dict(complete=True, passed=names, tokens=2 if hinted else 3, calls=1, unreported=0), []

        with patch.object(retry, 'measure', side_effect=measure):
            report = transfer.run(SimpleNamespace(model='fixture', port=1))
        self.assertEqual(len(roots), 2)
        self.assertTrue(all(not Path(root).exists() for root in roots))
        self.assertEqual(report['projects']['standard']['token_delta_with_seed'], 1)
        skipped = report['projects']['challenge']
        self.assertFalse(skipped['eligible'])
        self.assertIsNone(skipped['regression'])
        self.assertIsNone(skipped['token_delta_with_seed'])
        self.assertEqual((report['actual_calls'], report['reported_tokens']), (8, 22))

    def test_reject_seed_overlap(self):
        with tempfile.TemporaryDirectory() as tmp, self.assertRaisesRegex(ValueError, 'overlapping'):
            transfer.project(None, Path(tmp), transfer.SEEDS, transfer.HELD)

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_reported_output_exhaustion_is_a_known_loss(self):
        def edit(expr):
            return dict(line=3, replacement='return ' + expr)

        seeds = [edit('(x + DAYS - 1) // DAYS'), edit('(x + UNIT - 1) // UNIT')]
        development = [edit('(x + LIMIT - 1) // LIMIT'), edit('(x + WIDTH - 1) // WIDTH')]
        seating = edit('(x + 6) // 7')
        control = [seating, edit('(x + SIZE) // SIZE')]
        hinted = [seating, {}, {}]
        with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                model_server(seeds + development * 2 + control + hinted, completion_tokens=512) as port:
            report = transfer.project(SimpleNamespace(model='fixture', port=port), Path(tmp).resolve(),
                                      transfer.DEVELOPMENT[::2], transfer.VARIANTS[:2])
        self.assertTrue(report['complete'])
        self.assertTrue(report['regression'])
        self.assertEqual(report['comparisons']['held'], dict(lost=['header_blocks'], gained=[], token_delta=519))
        self.assertEqual(report['token_delta_with_seed'], 3 * 519)

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_verified_seed_privacy_and_unknown_usage(self):
        cases = transfer.SEEDS + 2 * transfer.DEVELOPMENT[:2] + 2 * transfer.HELD[:2]
        edits = []
        for _, _, setting, guard, *_ in cases:
            unit = setting.split()[0]
            edits.append(dict(line=8 if guard else 3, replacement=f'return (x + {unit} - 1) // {unit}'))
        for known in (True, False):
            requests = []
            with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                    model_server(edits, requests=requests, report_usage=known) as port:
                report = transfer.project(SimpleNamespace(model='fixture', port=port), Path(tmp).resolve(),
                                          transfer.DEVELOPMENT[:2], transfer.HELD[:2])
            self.assertEqual((report['complete'], report['eligible']), (known, known))
            self.assertEqual(report['token_delta_with_seed'], 20 if known else None)
            self.assertEqual(report['actual_calls'], len(requests))
            if not known:
                for batch in report['batches'].values():
                    self.assertEqual(batch['incomplete_tasks'], list(batch['costs']))
            self.assertEqual(len(requests), 10 if known else 6)
            self.assertEqual(sum(transfer.HINT in json.dumps(r) for r in requests), 4 if known else 0)
            for marker in ['test_invisible', 'independent/', 'chain.', tmp]:
                self.assertNotIn(marker, json.dumps(requests) + json.dumps(report))
            for marker in ['patch', 'return (x', 'DAYS', 'repo/', '.py', 'fixture']:
                self.assertNotIn(marker, json.dumps(report))
