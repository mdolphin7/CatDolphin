import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import compact, retry
from evals.fixture import model_server


class CompactTest(unittest.TestCase):
    def test_savings_require_equal_results_and_no_per_task_regression(self):
        control = dict(complete=True, passed=['a'], tokens=40, costs={'a': dict(tokens=40, calls=4)})
        candidate = dict(control, tokens=30, costs={'a': dict(tokens=30, calls=4)}, compacted_retries=1)
        self.assertEqual(compact.decide(control, candidate, True), 'observed_savings')
        for change, reason in [({'complete': False}, 'incomplete'), ({'passed': []}, 'regression'),
                               ({'compacted_retries': 0}, 'no_gain'), ({'tokens': 40}, 'no_gain'),
                               ({'costs': {'a': dict(tokens=41, calls=4)}}, 'cost_regression')]:
            self.assertEqual(compact.decide(control, dict(candidate, **change), True), reason)
        self.assertEqual(compact.decide(control, candidate, False), 'changed_results')
        self.assertEqual(compact.decide(dict(control, passed=[]), candidate, True), 'no_control_success')

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_fourth_call_recovery_and_private_diagnostics(self):
        def edit(expr):
            return dict(line=8, replacement='return ' + expr)

        # The constant passes the visible assertion but fails the independent suite.
        turns = [edit('2')] * 3 + [edit('(x + DAY - 1) // DAY')]
        turns += [edit('x'), edit('x + 1'), edit('x'), edit('x - FREE if x > FREE else 0')]
        turns += [{}, edit('x * 4'), edit('x * 4 if x * 4 < CAP else CAP')]
        turns += [edit('0'), dict(line=8, replacement=' return 0'), edit('LIMIT - x')]
        requests = []
        with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                patch.object(compact, 'CASES', compact.CASES[:4]), model_server(turns * 2, requests=requests) as port:
            report = compact.run(SimpleNamespace(model='fixture', port=port), Path(tmp).resolve())
        self.assertEqual(report['decision'], 'no_gain')  # Fixed usage in the fixture.
        self.assertTrue(report['same_results'])
        self.assertEqual(report['total_reported_tokens'], 280)
        self.assertEqual(report['paired_tokens_saved'], 0)
        control, candidate = report['batches'].values()
        self.assertEqual((control['compacted_retries'], candidate['compacted_retries']), (0, 2))
        for batch in (control, candidate):
            self.assertEqual((batch['invalid_edit'], batch['unchanged'], batch['repeated']), (1, 1, 4))
        self.assertEqual(len(candidate['passed']), 4)
        self.assertEqual(len(requests), 28)
        self.assertEqual(len(requests[3]['messages']), 8)
        for n in (2, 3):
            messages = requests[14+n]['messages']
            self.assertEqual(len(messages), 4)
            summary = messages[-1]['content']
            self.assertTrue(summary.startswith('Independent assertions failed'))
            self.assertIn(f'Same edit tried {n} times.', summary)
            self.assertEqual(summary.count('Same edit tried'), 1)
        # Nonadjacent, malformed and differently formatted replies keep full history.
        for index in range(4, 14):
            self.assertEqual(requests[index]['messages'], requests[index+14]['messages'])
        for marker in ['test_invisible', 'independent/', 'chain.']:
            self.assertNotIn(marker, json.dumps(requests) + json.dumps(report))
        for marker in ['patch', 'return ', '.py', 'messages']:
            self.assertNotIn(marker, json.dumps(report))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_losing_a_fourth_attempt_or_usage_blocks_savings(self):
        failure = dict(line=8, replacement='return 2')
        repair = dict(line=8, replacement='return (x + DAY - 1) // DAY')
        retained = dict(line=8, replacement='return x - FREE if x > FREE else 0')
        control = [failure]*3 + [repair, retained]
        candidate = [failure]*4 + [retained]
        for complete in (True, False):
            with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                    patch.object(compact, 'CASES', compact.CASES[:2]), model_server(
                        control + candidate, report_usage=complete) as port:
                report = compact.run(SimpleNamespace(model='fixture', port=port), Path(tmp).resolve())
            self.assertEqual(report['decision'], 'regression' if complete else 'incomplete')
            if not complete:
                self.assertIsNone(report['paired_tokens_saved'])
            else:
                self.assertFalse(report['same_results'])
