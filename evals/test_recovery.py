import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from evals import facts, handoff, recovery, retry
from evals.fixture import model_server


class RecoveryTest(unittest.TestCase):
    def test_missing_usage_withholds_groups_and_counts_calls(self):
        metrics = dict(complete=False, calls=2, unreported=1, invalid=1, tokens=20, seconds=1)
        report = recovery.summarize(metrics, {'private': {}})
        self.assertIsNone(report['rows'])
        self.assertEqual((report['calls'], report['reported_tokens']), (3, 20))
        self.assertNotIn('private', json.dumps(report))

    def test_late_recovery_and_mismatched_evidence(self):
        metrics = dict(complete=True, calls=4, unreported=0, invalid=0, tokens=60, seconds=1,
                       passed=['private'], retries=3, repeated=1)
        steps = ['visible_failed', 'repeated', 'rejected', 'verified']
        task = dict(attempt_outcomes=steps, calls=[dict(input=i, cached=3, output=5) for i in (4, 8, 12, 16)])
        report = recovery.summarize(metrics, {'private': task})
        self.assertEqual(report['rows'], {'visible_failed': dict(tasks=1, verified=1, retries=3,
                                                                repeated=1, tokens=60, retry_tokens=51)})
        for change in [dict(tokens=61), dict(passed=[]), dict(retries=2), dict(repeated=0)]:
            with self.assertRaises(ValueError):
                recovery.summarize(dict(metrics, **change), {'private': task})
        for first in ['private', 'verified', 'repeated']:
            steps[0] = first
            with self.assertRaises(ValueError):
                recovery.summarize(metrics, {'private': task})

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_verified_first_try_and_failed_retries(self):
        edit = dict(line=3, replacement='return x - FREE if x > FREE else 0')
        cases = facts.HELD[:2]
        with tempfile.TemporaryDirectory() as folder, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                model_server([edit, {}, {}], completion_tokens=512) as port:
            tmp = Path(folder).resolve()
            repo = tmp/'repo'
            repo.mkdir()
            frozen = json.dumps(retry.fixture(repo, cases))
            report = recovery.summarize(*handoff.measure(tmp, frozen, 'held', cases, 'control', 'fixture', port))
        self.assertEqual(report['rows']['verified']['retry_tokens'], 0)
        self.assertEqual(report['rows']['invalid_edit'], dict(tasks=1, verified=0, retries=1, repeated=0,
                                                              tokens=1038, retry_tokens=519))
        for marker in [folder, 'fixture', 'FREE', 'paid_pages', 'patch', 'test_invisible', 'run_id']:
            self.assertNotIn(marker, json.dumps(report))
