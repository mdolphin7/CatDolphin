import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals import retry, reuse


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
class LocalRuleTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.repo = root/'repo'
        self.repo.mkdir()
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--json', '--db', root/'ledger']
        self.plan = retry.fixture(self.repo, reuse.HELD + reuse.NEGATIVE)
        self.flags = ['--plan-stdin', '--local-rule', 'subtract-floor-zero']

    def invoke(self, name='parcel_fee', extra=()):
        return subprocess.run(self.cli + ['repair', name, '--repo', self.repo, *self.flags, *extra],
                              input=json.dumps(self.plan), text=True, capture_output=True, timeout=15)

    def status(self):
        status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertFalse(status['active'] or any(status['totals'].values()))
        self.assertTrue(all(r['label'] == 'local_repair' for r in status['runs']))
        return [r['state'] for r in status['runs']]

    def test_one_candidate_on_pinned_inputs_without_model_usage(self):
        source = self.repo/self.plan['tasks'][0]['file']
        source.write_text('uncommitted')
        out = self.invoke()
        self.assertEqual(out.returncode, 0, out.stderr)
        r = json.loads(out.stdout)
        self.assertEqual((r['base'], r['local_rule']), (self.plan['base'], 'subtract-floor-zero'))
        self.assertEqual((r['attempts'], r['candidate_checks'], r['holdout_checks']), (1, 1, 1))
        self.assertIn('+    return x - DISCOUNT if x > DISCOUNT else 0', r['patch'])
        self.assertNotIn('independent/', out.stdout)
        self.assertEqual(source.read_text(), 'uncommitted')
        self.assertEqual(self.status(), ['succeeded'])
        events = json.loads(subprocess.check_output(self.cli + ['events'], timeout=5))
        self.assertEqual([e['kind'] for e in events], ['started', 'finished'])

    def test_no_model_batch_or_external_code_options(self):
        for extra in [['--model', 'fixture'], ['--port', '1'], ['--attempts', '1'],
                      ['--max-output-tokens', '10'], ['--also', 'storage_fee'], ['--verify-pair'],
                      ['--record-experience'], ['--compact-repeats'], ['--preflight-integration'], ['--file', 'source.py', '--test', 'test.py']]:
            self.assertEqual(self.invoke(extra=extra).returncode, 2, extra)
        for flags in [[], self.flags[1:], ['--plan-stdin'], ['--plan-stdin', '--local-rule', 'other']]:
            self.flags = flags
            self.assertEqual(self.invoke().returncode, 2)
        self.assertEqual(self.status(), [])

    def test_contract_drift_and_hidden_conflict_withhold_patch(self):
        for name in ('floor_fee', 'peak_fee'):
            out = self.invoke(name)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
        for task in self.plan['tasks'][2:]:
            unit = task['goal'].split()[1]
            task['goal'] = f'Subtract {unit} from x with a minimum result of 0.'
            out = self.invoke(task['name'])
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
            self.assertNotIn('independent', out.stderr)
        self.plan['base'] = '0' * len(self.plan['base'])
        out = self.invoke()
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertEqual(self.status(), ['failed'] * 5)
        self.assertFalse(retry.git(self.repo, 'status', '--porcelain'))

    def commit(self):
        retry.git(self.repo, 'add', '.')
        retry.git(self.repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case')
        self.plan['base'] = retry.git(self.repo, 'rev-parse', 'HEAD')

    def test_rejects_nonliteral_setting_or_extra_source(self):
        task = self.plan['tasks'][0]
        policy = self.repo/task['shared_modules'][0]
        source = self.repo/task['file']
        original = policy.read_text()
        policy.write_text('DISCOUNT = 10 + 1\n')
        self.commit()
        out = self.invoke()
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        policy.write_text(original)
        source.write_text(source.read_text() + 'OTHER = 1\n')
        self.commit()
        out = self.invoke()
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertEqual(self.status(), ['failed', 'failed'])

    def test_local_timeout_does_not_leave_an_active_run(self):
        path = self.repo/self.plan['tasks'][0]['test']
        path.write_text('import time\ntime.sleep(4)\n' + path.read_text())
        self.commit()
        out = self.invoke(extra=['--timeout-secs', '1'])
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertEqual(self.status(), ['failed'])
