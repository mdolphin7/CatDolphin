import json
import os
from types import SimpleNamespace
import unittest

from evals import documents
from evals.fixture import model_server


class DocumentEvaluation(unittest.TestCase):
    def test_requires_exact_snapshot_locations_and_answer(self):
        row = dict(file=2, line=34, excerpt='support', source_sha256='digest')
        for key in row:
            result = documents.score(dict(text='ok', evidence=[dict(row, **{key: None})]), 'ok', {82: row})
            self.assertTrue(result['correct'])
            self.assertFalse(result['supported'])
        wrong = documents.score(dict(text='not ok', evidence=[row]), 'ok', {82: row})
        self.assertTrue(wrong['complete'])
        self.assertFalse(wrong['correct'] or wrong['supported'])
        with self.assertRaises(ValueError):
            documents.score(dict(text='ok', evidence=[dict(row, index=82)], selected_rows=[82],
                                 observed_rows=[], uncited_rows=[]), 'ok', {82: row})

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
    def test_observations_do_not_replace_citations(self):
        def read(start):
            return dict(action='read', start=start)

        answer = dict(action='answer', text='pause rollout', lines=[21, 82, 137])
        actions = [read(21), read(82), read(137), answer, read(1), dict(answer, lines=[137])]
        requests = []
        with model_server(actions, requests=requests) as port:
            result = documents.trial(SimpleNamespace(model='fixture', port=port), 'incident',
                                     os.environ['CATD_REPAIR_BINARY'])
        self.assertTrue(result['full']['supported'])
        self.assertEqual(result['full']['tokens'], 40)
        scoped = result['selected']
        self.assertEqual((scoped['calls'], scoped['observed'], scoped['tokens']), (2, 3, 20))
        self.assertTrue(scoped['correct'])
        self.assertFalse(scoped['complete'] or scoped['supported'])
        self.assertIn('Archived record', json.dumps(requests[:4]))
        self.assertNotIn('Archived record', json.dumps(requests[4:]))
        self.assertNotIn('pause rollout', json.dumps(result))
