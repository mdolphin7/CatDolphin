import os
import unittest
from unittest.mock import patch

from evals import skill
from evals.fixture import model_server


def actions(misses):
    for value in (2, 5, 13):
        yield dict(action='read', start=1)
        yield dict(action='answer', text=str(value), lines=[1])
    for i, line in enumerate(skill.POSITIONS):
        yield dict(action='read', start=line)
        if i < misses:
            # Correctly cite a different setting. The scorer must reject this.
            yield dict(action='answer', text='92', lines=[line + 1])
        else:
            yield dict(action='answer', text=str(251 + i * 13), lines=[line])


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'needs a local CLI')
class SettingComparison(unittest.TestCase):
    @patch.object(skill, 'POSITIONS', (1, 9, 23))
    def test_improvement_must_exceed_setup_cost(self):
        for misses in (1, 2):
            with self.subTest(misses=misses), model_server(actions(misses)) as port:
                result = skill.compare(os.environ['CATD_REPAIR_BINARY'], 'fixture', port)
                self.assertEqual(result['direct_corrections'], misses)
                self.assertEqual(result['replay_corrections'], 0)
                self.assertEqual(result['abstained'], 4)
                self.assertEqual(result['training_tokens'], 60)
                self.assertEqual(result['direct_tokens'], 60)
                self.assertEqual(result['passed'], misses > 1)

    def test_missing_usage_is_inconclusive(self):
        with model_server(actions(0), report_usage=False) as port:
            with self.assertRaisesRegex(RuntimeError, 'incomplete usage'):
                skill.compare(os.environ['CATD_REPAIR_BINARY'], 'fixture', port)
