import json
import os
import select
import signal
import sqlite3
from pathlib import Path
import subprocess
import sys
import tempfile
import time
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
        for task in self.plan['tasks']:
            task['goal'] += ' Input x is a plain integer.'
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

    def test_local_rule_still_requires_a_single_import(self):
        test = self.repo/self.plan['tasks'][0]['test']
        grouped = test.read_text().replace('import parcel_fee', 'import parcel_fee, DISCOUNT')
        other = test.with_name('test_other.py')
        other.write_text(grouped)
        self.commit()
        out = self.invoke()
        self.assertEqual(out.returncode, 0, out.stderr)
        other.unlink()
        test.write_text(grouped)
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unique approved', out.stderr)
        self.assertEqual(self.status(), ['succeeded', 'failed'])

    def test_expected_first_test_requires_a_unique_pinned_pair(self):
        test = self.repo/self.plan['tasks'][0]['test']
        original = test.read_text()
        test.write_text(original.replace('parcel_fee(7), 0', '0, parcel_fee(7)'))
        self.commit()
        test.write_text('uncommitted')
        out = self.invoke()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['base'], self.plan['base'])
        self.assertEqual(test.read_text(), 'uncommitted')
        test.write_text(original)
        test.with_name('test_other.py').write_text(original.replace('parcel_fee(7), 0', '0, parcel_fee(7)'))
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unique approved', out.stderr)
        self.assertEqual(self.status(), ['succeeded', 'failed'])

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
            self.assertIn('unsupported subtraction contract', out.stderr)
        for task in self.plan['tasks'][2:]:
            unit = task['goal'].split()[1]
            task['goal'] = f'Subtract {unit} from x with a minimum result of 0. Input x is a plain integer.'
            out = self.invoke(task['name'])
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
            self.assertIn('visible checks' if task['name'] == 'floor_fee' else 'independent checks', out.stderr)
            self.assertNotIn('test_invisible', out.stderr)
        self.plan['base'] = '0' * len(self.plan['base'])
        out = self.invoke()
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertIn('snapshot stale', out.stderr)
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
        self.assertIn('repair timed out', out.stderr)
        self.assertEqual(self.status(), ['failed'])

    def test_shared_module_imports_from_src_and_packages(self):
        task = self.plan['tasks'][0]
        for name in ('src/policy/parcel_fee.py', 'policy/parcel_fee/__init__.py', 'src/policy/parcel_fee/__init__.py'):
            target = self.repo/name
            target.parent.mkdir(parents=True, exist_ok=True)
            (self.repo/task['shared_modules'][0]).rename(target)
            task['shared_modules'] = [name]
            self.commit()
            out = self.invoke()
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertEqual(json.loads(out.stdout)['holdout_checks'], 1)
        self.assertEqual(self.status(), ['succeeded'] * 3)

    def test_head_change_during_patched_independent_suite_withholds_output(self):
        task = self.plan['tasks'][0]
        suite = self.repo/task['holdout']
        suite.write_text(suite.read_text() + 'import time\nif total(0) == 3: time.sleep(2)\n')
        self.commit()
        stage = self.repo.parent/'staging'
        stage.mkdir()
        def patched():
            for directory in stage.iterdir():
                try:
                    if (directory/task['holdout']).is_file() and 'else 0' in (directory/task['file']).read_text():
                        return True
                except FileNotFoundError:
                    continue  # An earlier suite may have just removed its snapshot.
            return False

        cmd = self.cli + ['repair', task['name'], '--repo', self.repo, *self.flags]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              env=dict(os.environ, TMPDIR=str(stage)), text=True) as child:
            try:
                child.stdin.write(json.dumps(self.plan))
                child.stdin.close()
                child.stdin = None
                deadline = time.monotonic() + 10
                while child.poll() is None and time.monotonic() < deadline:
                    if patched():
                        break
                    time.sleep(.02)
                else:
                    self.fail('independent candidate was not staged')
                (self.repo/'marker.txt').write_text('new commit')
                self.commit()
                stdout, stderr = child.communicate(timeout=10)
            finally:
                if child.poll() is None:
                    child.kill()
        self.assertTrue(child.returncode and not stdout)
        self.assertIn('HEAD changed', stderr)
        self.assertEqual(self.status(), ['failed'])

    def test_no_ordering_assumption_for_subtraction_only_inputs(self):
        task = self.plan['tasks'][0]
        task['goal'] = 'Subtract DISCOUNT from x with a minimum result of 0.'
        visible = self.repo/task['test']
        visible.write_text(visible.read_text() + '''
class Amount:
    def __sub__(self, value): return 13 - value
class Extra(unittest.TestCase):
    def test_amount(self): self.assertEqual(parcel_fee(Amount()), 2)
''')
        self.commit()
        out = self.invoke()
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertIn('unsupported subtraction contract', out.stderr)

    def test_shadowing_package_and_ambiguous_test_are_rejected(self):
        task = self.plan['tasks'][0]
        shadow = self.repo/'policy/parcel_fee/__init__.py'
        shadow.parent.mkdir()
        shadow.write_text('DISCOUNT = 11j\n')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unsupported subtraction contract', out.stderr)
        shadow.unlink()
        (self.repo/'spec/test_other.py').write_bytes((self.repo/task['test']).read_bytes())
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unique approved source/test match', out.stderr)
        self.assertEqual(self.status(), ['failed', 'failed'])

    def test_shadowing_parent_modules_are_rejected_in_both_import_roots(self):
        for name in ('policy.py', 'src/policy/__init__.py', 'src/policy.py', 'policy/__init__.py'):
            shadow = self.repo/name
            shadow.parent.mkdir(parents=True, exist_ok=True)
            shadow.write_text('OTHER = 1\n')
            self.commit()
            out = self.invoke()
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('unsupported subtraction contract', out.stderr)
            shadow.unlink()
        self.assertEqual(self.status(), ['failed'] * 4)

    def test_interrupt_at_run_start_cannot_strand_local_run(self):
        self.assertEqual(self.status(), [])
        cmd = self.cli + ['repair', 'parcel_fee', '--repo', self.repo, *self.flags]
        with sqlite3.connect(self.repo.parent/'ledger') as db, subprocess.Popen(
                cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as child:
            try:
                child.stdin.write(json.dumps(self.plan))
                child.stdin.close()
                child.stdin = None
                deadline = time.monotonic() + 5
                while not db.execute('SELECT count(*) FROM runs').fetchone()[0]:
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(.002)
                child.send_signal(signal.SIGINT)
                stdout, _ = child.communicate(timeout=8)
            finally:
                if child.poll() is None:
                    child.kill()
        self.assertTrue(child.returncode and not stdout)
        self.assertEqual(self.status(), ['cancelled'])

    def test_interrupt_while_delivering_or_waiting_for_finish_lock(self):
        # The CLI's current-thread runtime is paused during publication and finalization.
        # No asynchronous signal listener can run while either lock is held.
        for phase in ('delivery', 'lock', 'reader'):
            with self.subTest(phase=phase):
                self.interrupt_delivery(phase)
        self.assertEqual(self.status(), ['cancelled'] * 3)

    def interrupt_delivery(self, phase):
        reader, writer = os.pipe()
        try:
            os.set_blocking(writer, False)
            size = 0
            try:
                while True:
                    size += os.write(writer, b'x' * 4096)
            except BlockingIOError:
                os.set_blocking(writer, True)
            cmd = self.cli + ['repair', 'parcel_fee', '--repo', self.repo, *self.flags]
            with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=writer, stderr=subprocess.PIPE, text=True) as child:
                try:
                    child.stdin.write(json.dumps(self.plan))
                    child.stdin.close()
                    child.stdin = None
                    self.assertTrue(select.select([child.stderr], [], [], 10)[0])
                    self.assertIn('Local checks passed', child.stderr.readline())
                    with sqlite3.connect(self.repo.parent/'ledger') as db:
                        if phase == 'lock':
                            db.execute('BEGIN IMMEDIATE')
                        elif phase in ('reader', 'exhausted'):
                            db.execute('BEGIN')
                            self.assertEqual(db.execute("SELECT count(*) FROM runs WHERE state='running'").fetchone()[0], 1)
                        else:
                            child.send_signal(signal.SIGINT)
                            time.sleep(.1)
                        while size:
                            size -= len(os.read(reader, size))
                        if phase != 'delivery':
                            self.assertTrue(select.select([reader], [], [], 4)[0])
                            self.assertTrue(os.read(reader, 4096))
                            child.send_signal(signal.SIGINT)
                            if phase == 'exhausted':
                                # Two five-second SQLite busy waits can oversleep on hosted macOS.
                                # Allow scheduling slack without releasing the lock or changing CLI limits.
                                _, error = child.communicate(timeout=30)
                                self.assertNotEqual(child.returncode, 0)
                                self.assertIn('catd finish 1 cancelled', error)
                                return
                            time.sleep(5.4 if phase == 'reader' else .1)
                    child.communicate(timeout=6)
                finally:
                    if child.poll() is None:
                        child.kill()
            self.assertNotEqual(child.returncode, 0)
        finally:
            os.close(reader)
            os.close(writer)

    def test_independent_helper_cannot_shadow_separately_loaded_policy(self):
        task = self.plan['tasks'][0]
        source = self.repo/task['file']
        source.write_text(source.read_text().replace('policy.parcel_fee', 'policy'))
        task['shared_modules'] = ['src/policy.py']
        (self.repo/'src').mkdir()
        (self.repo/'src/policy.py').write_text('DISCOUNT = 11\n')
        (self.repo/'independent/policy.py').write_text('DISCOUNT = 12\n')
        task['holdout_modules'].append('independent/policy.py')
        (self.repo/task['holdout']).write_text('''import unittest, src.policy
from chain.parcel_fee import total
class Private(unittest.TestCase):
    def test_hidden(self):
        self.assertEqual(total(0), 3)
        self.assertEqual(total(13), 10)
''')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertNotIn('test_hidden', out.stderr)
        self.assertEqual(self.status(), ['failed'])

    def test_private_suite_must_call_target_with_pinned_value_before_cleanup(self):
        task = self.plan['tasks'][0]
        suite = self.repo/task['holdout']
        for body in ['self.assertTrue(callable(total))', '''original = source.DISCOUNT
        self.addCleanup(setattr, source, 'DISCOUNT', original)
        source.DISCOUNT = 12
        self.assertEqual(total(13), 10)''']:
            suite.write_text(f'''import unittest, billing.parcel_fee as source
from chain.parcel_fee import total
class Private(unittest.TestCase):
    def test_hidden(self):
        {body}
''')
            self.commit()
            out = self.invoke()
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('local baseline did not verify', out.stderr)
            self.assertNotIn('test_hidden', out.stderr)
        self.assertEqual(self.status(), ['failed', 'failed'])

    def test_float_at_discovery_invalidates_later_integer_example(self):
        visible = self.repo/self.plan['tasks'][0]['test']
        visible.write_text(visible.read_text() + 'example = parcel_fee(13.5)\n')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('local baseline did not verify', out.stderr)
        self.assertEqual(self.status(), ['failed'])

    @unittest.skipUnless(sys.platform == 'darwin', 'Linux sandbox limits new threads')
    def test_worker_call_invalidates_main_thread_success(self):
        visible = self.repo/self.plan['tasks'][0]['test']
        visible.write_text(visible.read_text() + '''
    def test_worker(self):
        from concurrent.futures import ThreadPoolExecutor
        self.assertEqual(parcel_fee(13), 2)
        with ThreadPoolExecutor(max_workers=1) as pool:
            self.assertEqual(pool.submit(parcel_fee, 13.5).result(), 2.5)
''')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('local baseline did not verify', out.stderr)
        self.assertEqual(self.status(), ['failed'])

    @unittest.skipUnless(sys.platform == 'darwin', 'Linux sandbox limits new threads')
    def test_raw_thread_alias_is_not_a_single_threaded_suite(self):
        visible = self.repo/self.plan['tasks'][0]['test']
        visible.write_text(visible.read_text() + '''
    def test_worker(self):
        import _thread, threading
        done = threading.Event()
        _thread.start_new(done.set, ())
        self.assertTrue(done.wait(2))
''')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('local baseline did not verify', out.stderr)
        self.assertEqual(self.status(), ['failed'])

    def test_local_suites_cannot_temporarily_change_profiling(self):
        visible = self.repo/self.plan['tasks'][0]['test']
        original = visible.read_text()
        for extra in ['import sys; sys.setprofile(sys.getprofile())',
                      '    def test_profile(self): import sys; sys.setprofile(sys.getprofile())']:
            visible.write_text(original + extra + '\n')
            self.commit()
            out = self.invoke()
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('local baseline did not verify', out.stderr)
        self.assertEqual(self.status(), ['failed', 'failed'])

    def test_persistent_lock_gives_recovery_command(self):
        self.interrupt_delivery('exhausted')
        subprocess.check_output(self.cli + ['finish', '1', 'cancelled'], timeout=5)
        self.assertEqual(self.status(), ['cancelled'])

    def test_suite_directories_cannot_shadow_reviewed_import(self):
        task = self.plan['tasks'][0]
        for suite in ('test', 'holdout'):
            for name in ('policy.py', 'policy/parcel_fee.py', 'policy/parcel_fee/__init__.py'):
                shadow = (self.repo/task[suite]).parent/name
                shadow.parent.mkdir(parents=True, exist_ok=True)
                shadow.write_text('DISCOUNT = 12\n')
                self.commit()
                out = self.invoke()
                self.assertTrue(out.returncode and not out.stdout)
                self.assertIn('unsupported subtraction contract', out.stderr)
                shadow.unlink()
        self.assertEqual(self.status(), ['failed'] * 6)

    def test_competing_bytecode_and_native_modules_are_never_loaded(self):
        names = ['policy/parcel_fee.so', 'policy/parcel_fee.abi3.so', 'src/policy/parcel_fee.pyc',
                 'spec/policy/__init__.pyc', 'independent/policy.cpython-311-darwin.so',
                 'policy/__pycache__/parcel_fee.cpython-311.pyc']
        for name in names:
            shadow = self.repo/name
            shadow.parent.mkdir(parents=True, exist_ok=True)
            shadow.write_bytes(b'not an importable module')
            self.commit()
            out = self.invoke()
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('unsupported subtraction contract', out.stderr)
            shadow.unlink()
        self.assertEqual(self.status(), ['failed'] * len(names))

    def test_dotted_source_sibling_is_not_a_shadow_but_source_package_is(self):
        (self.repo/'policy/parcel_fee.notes.py').write_text('OTHER = 1\n')
        self.commit()
        self.assertEqual(self.invoke().returncode, 0)
        shadow = self.repo/'billing/parcel_fee/__init__.py'
        shadow.parent.mkdir()
        shadow.write_text('OTHER = 2\n')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unsupported subtraction contract', out.stderr)

    def test_cache_suffix_in_package_name_is_preserved(self):
        task = self.plan['tasks'][0]
        source = self.repo/task['file']
        source.write_text(source.read_text().replace('policy.parcel_fee', 'rates__pycache__'))
        task['shared_modules'] = ['rates__pycache__.py']
        (self.repo/'rates__pycache__.py').write_text('DISCOUNT = 11\n')
        shadow = self.repo/'rates__pycache__/__init__.py'
        shadow.parent.mkdir()
        shadow.write_text('DISCOUNT = 12\n')
        self.commit()
        out = self.invoke()
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('unsupported subtraction contract', out.stderr)
