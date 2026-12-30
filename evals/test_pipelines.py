import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from evals import pipelines, retry
from evals.fixture import model_server


class PipelineTest(unittest.TestCase):
    def test_full_cost_includes_failed_work_and_requires_complete_usage(self):
        failed = dict(integration='failed', complete=True, calls=4, reported_tokens=120, seconds=4)
        passed = dict(failed, integration='passed', calls=2, reported_tokens=30, seconds=1)
        self.assertIsNone(pipelines.summarize({'a': failed})['per_delivery'])
        result = pipelines.summarize({'a': failed, 'b': passed, 'c': passed})
        self.assertEqual(result['delivered'], 2)
        self.assertEqual(result['per_delivery'], dict(calls=4, reported_tokens=90, seconds=3))
        result = pipelines.summarize({'a': dict(failed, complete=False), 'b': passed})
        self.assertIsNone(result['per_delivery'])
        self.assertEqual(result['reported_tokens'], 150)

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_holdout_reference_and_conflicting_integration(self):
        expressions = ('x // WIDTH', 'x * STRIDE', '(x + 2) % LANES', 'x + BASE',
                       '(x + BLOCK - 1) // BLOCK', 'x + SPARE', 'x // SIZE', 'x * 3 if x * 3 < LIMIT else LIMIT')
        edits = [dict(line=3, replacement='return ' + expr) for expr in expressions]
        projects = dict(pipelines.HOLDOUT)
        pair, expected = projects['pagination']
        projects['conflict'] = pair, expected + [(0, 1)]
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), model_server(
                edits + edits[:2], requests=requests) as port:
            report = pipelines.run(SimpleNamespace(model='fixture', port=port), projects)
        self.assertEqual((report['delivered'], report['calls'], len(requests)), (4, 10, 10))
        self.assertEqual(report['groups']['conflict']['integration'], 'failed')
        for marker in ['test_pipeline', 'test_invisible', 'workflow.py', 'combined.py', 'independent/']:
            self.assertNotIn(marker, json.dumps(requests))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_reference_edits_pass_each_composition_without_private_evidence(self):
        edits = [dict(line=line, replacement='return ' + expr) for line, expr in [
            (3, 'x - INCLUDED if x > INCLUDED else 0'), (3, '(x + SIZE - 1) // SIZE'),
            (3, '(x + MINUTES - 1) // MINUTES'), (3, 'x * 4 if x * 4 < CAP else CAP'),
            (3, '(x + SIZE - 1) // SIZE'), (3, 'x * PRICE if x <= 5 else 0'),
            (8, 'x * 4 if x * 4 < CAP else CAP'), (3, 'x - BONUS if x > BONUS else 0')]]
        requests = []
        with patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), model_server(edits, requests=requests) as port:
            report = pipelines.run(SimpleNamespace(model='fixture', port=port))
        self.assertEqual((report['delivered'], report['calls'], len(requests)), (4, 8, 8))
        self.assertEqual(report['per_delivery']['reported_tokens'], 20)
        for marker in ['test_pipeline', 'test_invisible', 'workflow.py', 'combined.py', 'independent/']:
            self.assertNotIn(marker, json.dumps(requests))
        for marker in ['patch', 'return ', '.py', 'fixture', 'units_due', 'run_id']:
            self.assertNotIn(marker, json.dumps(report))

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_conflict_and_missing_usage_cannot_deliver(self):
        edits = [{}, dict(line=3, replacement='x - INCLUDED if x > INCLUDED else 0'),
                 dict(line=3, replacement='return (x + SIZE - 1) // SIZE')]
        for known in (True, False):
            with tempfile.TemporaryDirectory() as folder, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                    model_server(edits, report_usage=known) as port:
                row = pipelines.measure(SimpleNamespace(model='fixture', port=port), Path(folder).resolve(),
                                        pipelines.SHIPPING, [(50, 6)])
            self.assertEqual(row['complete'], known)
            self.assertEqual(row['integration'], 'failed' if known else 'skipped')
            self.assertEqual((row['verified'], row['recovered']), (2, 1) if known else (0, 0))
            self.assertEqual((row['calls'], row['unreported']), (3, 0) if known else (2, 2))
