import os
import subprocess
import unittest
from unittest.mock import patch

from evals import skill
from evals.fixture import model_server


def training():
    for value in (2, 5, 13):
        yield dict(action='read', start=1)
        yield dict(action='answer', text=str(value), lines=[1])


def actions(misses):
    yield from training()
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

    @patch.object(skill, 'POSITIONS', (1, 2, 3, 4, 5))
    def test_rejected_answers_are_scored_with_usage(self):
        def replies():
            yield from training()
            for text, lines in [('', [1]), ('264', []), ('277', [99]), ('absent', [4])]:
                yield dict(action='read', start=1)
                yield dict(action='answer', text=text, lines=lines)
            for _ in range(6):
                yield dict(action='read', start=1)

        with model_server(replies()) as port:
            report = skill.compare(os.environ['CATD_REPAIR_BINARY'], 'fixture', port)
        self.assertEqual(report['direct_corrections'], 5)
        self.assertEqual(report['direct_tokens'], 140)
        self.assertEqual(report['replay_corrections'], 0)

    def test_provider_failure_and_timeout_abort_after_training(self):
        run = subprocess.run
        for failure in (subprocess.CompletedProcess([], 1, b'', b'catd: model returned HTTP 503'),
                        subprocess.TimeoutExpired('catd', 60)):
            def invoke(cmd, **kwargs):
                if 'ask' not in cmd:
                    return run(cmd, **kwargs)
                if isinstance(failure, Exception):
                    raise failure
                return failure

            with self.subTest(failure=failure), model_server(training()) as port:
                expected = subprocess.TimeoutExpired if isinstance(failure, Exception) else RuntimeError
                with patch('evals.skill.subprocess.run', side_effect=invoke), self.assertRaises(expected) as raised:
                    skill.compare(os.environ['CATD_REPAIR_BINARY'], 'fixture', port)
                if expected is RuntimeError:
                    self.assertIn('ask failed', str(raised.exception))
