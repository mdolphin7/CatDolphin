"""CLI tests with one synthetic project and an explicitly supplied plan."""
import json
import os
import select
import signal
import socket
import sqlite3
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

from evals.fixture import STALL, model_server
from project import git


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and repair sandbox')
class PlanTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / 'project'
        self.root.mkdir()
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--db', str(self.root.parent / 'ledger'), '--json']
        git(self.root, 'init', '-q', '--template=')
        tasks = []
        for name, symbol, example, expected in [('hour', 'next_hour', 23, 0), ('step', 'add_two', 1, 3)]:
            source, test, hidden = name+'.py', 'test_'+name+'.py', 'private_'+name+'.py'
            (self.root/source).write_text(f'def {symbol}(x):\n    return x + 1\n')
            imports = f'from {name} import {symbol}\nimport unittest\nclass Checks(unittest.TestCase):\n'
            (self.root/test).write_text(imports + '    def test_example(self):\n'
                + f'        self.assertEqual({symbol}({example}), {expected})\n')
            (self.root/hidden).write_text(imports + '    def test_private_marker(self):\n'
                + f'        self.assertEqual({symbol}(4), {5 if name == "hour" else 6})\n')
            tasks.append(dict(name=name, symbol=symbol, goal='fix '+name, file=source, test=test, holdout=hidden))
        (self.root/'decoy.py').write_text('def next_hour(x):\n    return x\n')
        self.plan = dict(root=str(self.root), base=self.commit(), tasks=tasks)

    def commit(self):
        git(self.root, 'add', '.')
        git(self.root, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'test')
        return git(self.root, 'rev-parse', 'HEAD')

    def invoke(self, plan, task='hour', port=1, extra=()):
        data = plan if isinstance(plan, str) else json.dumps(plan)
        return subprocess.run(self.cli + ['repair', task, '--repo', self.root, '--plan-stdin',
            '--model', 'fixture', '--port', str(port), *extra], input=data, capture_output=True,
            text=True, timeout=20)

    def test_list_tasks_is_pinned_private_and_does_not_open_a_ledger(self):
        cmd = self.cli + ['list-tasks', '--repo', self.root]

        def listing(plan):
            return subprocess.run(cmd, input=json.dumps(plan), text=True, capture_output=True, timeout=12)

        tasks = [dict(name=t['name'], symbol=t['symbol']) for t in self.plan['tasks']]
        for pair in (None, ['hour', 'step']):
            if pair:
                self.cross_file_fixture()
            result = listing(self.plan)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), dict(base=self.plan['base'], tasks=tasks, integration=pair))
            self.assertFalse(result.stderr)
        first, second = self.plan['tasks']
        for change in [dict(root=str(self.root.parent)), dict(base='0'*40), dict(tasks=[first, first]),
                       dict(tasks=[first, dict(second, extra=True)]), dict(tasks=[first, dict(second, holdout=first['file'])]),
                       dict(integration=dict(self.plan['integration'], tasks=['hour', 'unknown'])),
                       dict(integration=dict(self.plan['integration'], shared_modules=['limits.py']))]:
            result = listing(dict(self.plan, **change))
            self.assertTrue(result.returncode and not result.stdout)
            self.assertNotIn('private_', result.stderr)
        self.assertFalse((self.root.parent/'ledger').exists())
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_grouped_preview_uses_only_the_unique_pinned_link(self):
        self.cross_file_fixture()
        source, test = self.root/'step.py', self.root/'test_step.py'
        source.write_text(source.read_text() + 'UNIT = 1\n')
        single = test.read_text()
        test.write_text(single.replace('import add_two', 'import UNIT, add_two'))
        self.plan['base'] = self.commit()
        duplicate = self.root/'step_test.py'
        duplicate.write_text(single)

        def preview():
            return subprocess.run(self.cli + ['list-tasks', '--repo', self.root, '--locate', 'step'],
                                  input=json.dumps(self.plan), capture_output=True, text=True, timeout=13)

        result = preview()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)['candidate'], dict(
            file='step.py', definition_line=1, test='test_step.py', import_line=1, assertion_line=5))
        self.assertNotIn('private_', result.stdout)
        self.plan['base'] = self.commit()
        duplicate.unlink()
        result = preview()
        self.assertTrue(result.returncode and not result.stdout)
        self.assertNotIn('private_', result.stderr)
        self.assertFalse((self.root.parent/'ledger').exists())

    def test_locate_reviewed_task_only_shows_the_pinned_public_link(self):
        def locate(plan, name='hour'):
            return subprocess.run(self.cli + ['list-tasks', '--repo', self.root, '--locate', name],
                                  input=json.dumps(plan), capture_output=True, text=True, timeout=13)

        (self.root/'hour.py').write_text('dirty checkout')
        result = locate(self.plan)
        self.assertEqual(result.returncode, 0, result.stderr)
        candidate = dict(file='hour.py', definition_line=1, test='test_hour.py', import_line=1, assertion_line=5)
        self.assertEqual(json.loads(result.stdout), dict(base=self.plan['base'], name='hour', symbol='next_hour',
                                                        candidate=candidate, integration=None))
        self.assertFalse(result.stderr)
        self.assertEqual((self.root/'hour.py').read_text(), 'dirty checkout')
        first = self.plan['tasks'][0]
        for result in [locate(self.plan, 'next_hour'), locate(dict(self.plan, base='0'*40)),
                       locate(dict(self.plan, tasks=[dict(first, file='decoy.py')])),
                       locate(dict(self.plan, tasks=[dict(first, test='unknown.py')]))]:
            self.assertTrue(result.returncode and not result.stdout)
            self.assertNotIn('private_', result.stderr)
        git(self.root, 'restore', 'hour.py')
        self.cross_file_fixture()
        self.assertEqual(json.loads(locate(self.plan).stdout)['integration'], ['hour', 'step'])
        self.plan['tasks'].append(dict(first, name='other'))
        outside = locate(self.plan, 'other')
        self.assertTrue(outside.returncode and not outside.stdout)
        (self.root/'test_extra.py').write_text((self.root/'test_hour.py').read_text())
        self.plan['base'] = self.commit()
        ambiguous = locate(self.plan)
        self.assertTrue(ambiguous.returncode and not ambiguous.stdout)
        self.assertFalse((self.root.parent/'ledger').exists())

    def terminal_picker(self, port, requests, options, prompts, markers=()):
        import pty
        import sys
        bootstrap = ('import fcntl,termios,sys; fcntl.ioctl(2,termios.TIOCSCTTY,0); '
                     'sys.path.insert(0,sys.argv.pop(1)); from ui import repair; '
                     'repair.CLI=sys.argv.pop(1); sys.exit(repair.main())')

        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        cmd = [sys.executable, '-I', '-c', bootstrap, Path(__file__).resolve().parents[1], self.cli[0],
               '--repo', self.root, '--model', 'fixture', '--port', str(port), *options]
        with tempfile.TemporaryFile() as report, subprocess.Popen(
                cmd, start_new_session=True, stdin=subprocess.PIPE, stderr=slave, stdout=report,
                env=dict(os.environ, CATD_DB=self.cli[2])) as child:
            try:
                child.stdin.write(json.dumps(self.plan).encode())
                child.stdin.close()
                display = b''
                deadline = time.monotonic() + 30
                while child.poll() is None:
                    self.assertLess(time.monotonic(), deadline)
                    if select.select([master], [], [], 0.05)[0]:
                        display += os.read(master, 4096)
                    if prompts and prompts[0][0] in display:
                        self.assertFalse(requests or (self.root.parent/'ledger').exists())
                        os.write(master, prompts.pop(0)[1] + b'\n')
                while select.select([master], [], [], 0)[0]:
                    chunk = os.read(master, 4096)
                    if not chunk:
                        break
                    display += chunk
                self.assertFalse(prompts, display)
                for marker in markers:
                    self.assertIn(marker, display)
                self.assertNotIn(b'private_', display)
                if child.returncode:
                    self.assertNotIn(b'changed lines only', display)
                elif '--verify-pair' in options:
                    self.assertIn(b'Jointly verified pair', display)
                    self.assertNotIn(b'Independent repair', display)
                    self.assertIn(b'+    return x + 2', display)
                report.seek(0)
                return child.returncode, report.read()
            finally:
                if child.poll() is None:
                    child.kill()

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_terminal_single_review_keeps_json(self):
        requests = []
        with model_server([dict(line=2, replacement='return (x + 1) % 24')], requests=requests) as port:
            code, output = self.terminal_picker(port, requests, [],
                [(b'Task name: ', b'hour'), (b'Type repair hour: ', b'repair hour')],
                [b'Single repair', b'changed lines only', b'-    return x + 1', b'+    return (x + 1) % 24'])
        self.assertEqual(code, 0)
        self.assertIn('+    return (x + 1) % 24', json.loads(output)['patch'])
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_numbered_single_maps_to_selected_task(self):
        requests = []
        with model_server([dict(line=2, replacement='return x + 2')], requests=requests) as port:
            code, output = self.terminal_picker(port, requests, [],
                [(b'Task name: ', b'2'), (b'Type repair 2: ', b'repair 2')], [b'2. step  step.py:1'])
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(output)['file'], 'step.py')

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_numbered_pair_uses_filtered_order_and_exact_confirmation(self):
        edits = self.cross_file_fixture()
        self.plan['tasks'].insert(0, dict(self.plan['tasks'][0], name='other'))
        requests = []
        with model_server(edits, requests=requests) as port:
            for invalid in (b'1 step', b'1 1', b'1 3', b'other step', b'01 2'):
                code, output = self.terminal_picker(port, requests, ['--verify-pair'],
                    [(b'Two task names: ', invalid)])
                self.assertTrue(code and not output and not requests)
            for confirmation in (b'repair 2 1', b'repair 1 2'):
                code, output = self.terminal_picker(port, requests, ['--verify-pair'],
                    [(b'Two task names: ', b'1 2'), (b'Type repair 1 2: ', confirmation)],
                    [b'1. hour  hour.py:1', b'2. step  step.py:1'])
                if confirmation == b'repair 2 1':
                    self.assertTrue(code and not output and not requests)
        self.assertEqual(code, 0)
        self.assertEqual([t['name'] for t in json.loads(output)['tasks']], ['hour', 'step'])

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_terminal_review_separates_independent_edits(self):
        requests = []
        edits = [dict(line=2, replacement='return (x + 1) % 24'), dict(line=2, replacement='return x + 2')]
        with model_server(edits, requests=requests) as port:
            code, output = self.terminal_picker(port, requests, ['--batch'],
                [(b'Task numbers: ', b'1 2'), (b'Type batch 1 2: ', b'batch 1 2')],
                [b'Independent repair hour', b'Independent repair step', b'+    return x + 2'])
        self.assertEqual(code, 0)
        self.assertNotIn('combined_patch', json.loads(output))

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_terminal_picker_requires_explicit_pair_confirmation(self):
        edits = self.cross_file_fixture()
        requests = []

        def choose(port, confirmation):
            return self.terminal_picker(port, requests, ['--verify-pair'],
                                        [(b'Two task names: ', b'hour step'), (b'Type repair hour step: ', confirmation)],
                                        (self.plan['base'].encode(), b'hour.py:1', b'test_step.py:5'))

        with model_server(edits, requests=requests) as port:
            code, output = self.terminal_picker(port, requests, ['--batch'], [], [b'requires --verify-pair'])
            self.assertTrue(code and not output and not requests)
            code, output = choose(port, b'repair step hour')
            self.assertTrue(code and not output and not requests)
            code, output = choose(port, b'repair hour step')
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(output)['integration'], 'passed')
        self.assertEqual(len(requests), 2)
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    @unittest.skipUnless(os.name == 'posix', 'requires a controlling terminal')
    def test_terminal_batch_is_ordered_independent_and_explicit(self):
        requests = []
        edits = [dict(line=2, replacement='return x')] * 2 + [dict(line=2, replacement='return (x + 1) % 24')]
        self.plan['tasks'].extend(dict(self.plan['tasks'][0], name=f'extra{i}') for i in range(7))
        with model_server(edits, requests=requests) as port:
            for invalid in (b'1', b'2 2', b'1 10', b'1 2 3 4 5 6 7 8 9'):
                code, output = self.terminal_picker(port, requests, ['--batch'], [(b'Task numbers: ', invalid)])
                self.assertTrue(code and not output and not requests)
            for confirmation in (b'batch 1 2', b'batch 2 1'):
                code, output = self.terminal_picker(port, requests, ['--batch'],
                    [(b'Task numbers: ', b'2 1'), (b'Type batch 2 1: ', confirmation)],
                    (b'2. step  step.py:1', b'1. hour  hour.py:1'))
                self.assertNotEqual(code, 0)
                if confirmation == b'batch 1 2':
                    self.assertFalse(output or requests)
        report = json.loads(output)
        self.assertEqual([item['name'] for item in report['tasks']], ['step', 'hour'])
        self.assertIsNone(report['tasks'][0]['receipt'])
        self.assertEqual(report['tasks'][1]['receipt']['holdout_tests'], 1)
        self.assertNotIn('combined_patch', report)
        self.assertNotIn('integration', report)
        self.assertEqual(len(requests), 3)
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_multiple_tasks_and_missing_usage(self):
        for name, change in [('hour', '(x + 1) % 24'), ('step', 'x + 2')]:
            action = dict(line=2, replacement='return '+change)
            with model_server([action]) as port:
                out = self.invoke(self.plan, name, port)
            self.assertEqual(out.returncode, 0, out.stderr)
            result = json.loads(out.stdout)
            self.assertEqual(result['base'], self.plan['base'])
            self.assertEqual(result['file'], name+'.py')
            self.assertIn('Repair succeeded | attempts: verified', out.stderr)
            self.assertIn(f"Run {result['run_id']} | 10 reported tokens | 1 calls | 0 missing usage reports", out.stderr)
            self.assertNotIn('changed_line', result)
            self.assertEqual(result['holdout_tests'], 1)
            self.assertIn('+    return '+change, result['patch'])
        with model_server([action], report_usage=False) as port:
            out = self.invoke(self.plan, 'step', port)
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('complete usage', out.stderr)
        self.assertIn('Repair failed | attempts: missing_usage', out.stderr)
        self.assertIn('0 reported tokens | 1 calls | 1 missing usage reports', out.stderr)
        self.assertFalse(out.stdout)
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual(status['totals']['unreported_calls'], 1)
        self.assertEqual(status['runs'][-1]['state'], 'failed')
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_unavailable_summary_preserves_verified_receipt_and_exit(self):
        from contextlib import closing

        # Inject an inconsistent final snapshot only in this disposable fixture.
        # Each test gets a fresh ledger so the trigger cannot affect another run.
        def actions(change):
            yield dict(line=2, replacement='return 0')
            with closing(sqlite3.connect(self.cli[2])) as db, db:
                db.execute(f"""CREATE TRIGGER fixture AFTER UPDATE OF state ON runs
                               WHEN NEW.state='succeeded' BEGIN {change}; END""")
            yield dict(line=2, replacement='return (x + 1) % 24')

        for scenario, change in [('count', "DELETE FROM events WHERE call_id='1'"),
                                 ('state', "UPDATE runs SET state='failed' WHERE id=NEW.id")]:
            with self.subTest(scenario=scenario), model_server(actions(change)) as port:
                self.cli[2] = str(self.root.parent/scenario)
                out = self.invoke(self.plan, port=port)
                self.assertEqual(out.returncode, 0, out.stderr)
                self.assertEqual(out.stderr.strip(), 'Run 1 | final status or usage unavailable')
                with closing(sqlite3.connect(self.cli[2])) as db:
                    snapshot = db.execute('SELECT state, (SELECT count(call_id) FROM events) FROM runs').fetchone()
                self.assertEqual(snapshot, ('succeeded', 1) if scenario == 'count' else ('failed', 2))
                receipt = json.loads(out.stdout)
                self.assertEqual(receipt['attempts'], 2)
                self.assertEqual(receipt['holdout_tests'], 1)
                self.assertIn('+    return (x + 1) % 24', receipt['patch'])

    def test_failed_reviewed_repair_reports_only_attempt_codes_and_usage(self):
        actions = [dict(line=2, replacement='return 0'), dict(line=2, replacement='return 0')]
        with model_server(actions) as port:
            out = self.invoke(self.plan, port=port)
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('Repair failed | attempts: independent_failed, repeated', out.stderr)
        self.assertIn('20 reported tokens | 2 calls | 0 missing usage reports', out.stderr)
        for marker in ('private_', 'hour.py', 'fix hour', 'return 0'):
            self.assertNotIn(marker, out.stderr)

    def test_equivalent_edit_in_an_unapproved_helper_is_rejected(self):
        for program, line in [
            ('def helper(x):\n    return x + 1\ndef add_two(x):\n    return helper(x)\n', 2),
            ('def add_two(x):\n    def helper(y):\n        return y + 1\n    return helper(x)\n', 3),
        ]:
            (self.root/'step.py').write_text(program)
            self.plan['base'] = self.commit()
            wrong = dict(line=line, replacement='return '+('x' if line == 2 else 'y')+' + 2')
            with model_server([wrong]) as port:
                out = self.invoke(self.plan, 'step', port, ['--attempts', '1'])
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('attempt budget', out.stderr)

    def test_invalid_authorization_never_starts_inference(self):
        plan = self.plan
        first, second = plan['tasks']
        encoded = json.dumps(plan)
        for bad in [dict(plan, root=str(self.root.parent)), dict(plan, base=plan['base'][:8]),
                    dict(plan, command='x'), dict(plan, tasks=[]), dict(plan, tasks=[first, first]),
                    dict(plan, tasks=[first, dict(second, holdout=first['test'].upper()[:-3]+'.py')]),
                    dict(plan, tasks=[dict(first, file='decoy.py')]), dict(plan, tasks=[dict(first, extra=True)]),
                    dict(plan, tasks=[dict(first, test='../outside.py')]), dict(plan, tasks=[list(first.values())]),
                    encoded.replace('{', '{"root":"other",', 1),
                    encoded.replace('"symbol":', '"symbol":"other", "symbol":', 1), ' ' * 65537]:
            with self.subTest(plan_type=type(bad)):
                out = self.invoke(bad)
                self.assertTrue(out.returncode and not out.stdout)
                self.assertNotIn('sending request', out.stderr)
        self.assertIn('not approved', self.invoke(plan, 'unknown').stderr)
        self.assertNotEqual(self.invoke(plan, extra=['--file','hour.py','--test','test_hour.py']).returncode, 0)
        (self.root/'test_other.py').write_bytes((self.root/'test_hour.py').read_bytes())
        base = self.commit()
        self.assertIn('HEAD differs', self.invoke(plan).stderr)
        self.assertIn('expected one candidate', self.invoke(dict(plan, base=base)).stderr)
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual(status['active'], 0)
        self.assertEqual(status['totals']['calls'], 0)

    def test_batch_rejects_all_invalid_names_before_dispatch(self):
        for extra in [['--also', 'unknown'], ['--also', 'hour'], ['--also', 'step'] * 8]:
            out = self.invoke(self.plan, extra=extra)
            self.assertTrue(out.returncode and not out.stdout)
        self.assertFalse(json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['runs'])
        out = subprocess.run(self.cli + ['repair', 'hour', '--also', 'step', '--model', 'fixture'],
                             capture_output=True, timeout=5)
        self.assertTrue(out.returncode and not out.stdout)

    def test_batch_partial_failure_is_scoped_and_preserves_order(self):
        hour = dict(line=2, replacement='return (x + 1) % 24')
        step = dict(line=2, replacement='return x + 2')
        with model_server([step]) as port:
            self.assertEqual(self.invoke(self.plan, 'step', port).returncode, 0)
        with model_server([hour, hour, hour]) as port:
            out = self.invoke(self.plan, 'step', port, ['--also','hour'])
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        self.assertEqual([r['name'] for r in report['tasks']], ['step','hour'])
        self.assertEqual((report['failed'],report['succeeded'],report['retries']), (1,1,1))
        self.assertIsNone(report['tasks'][0]['receipt'])
        self.assertEqual(report['tasks'][0]['failure_reason'], 'attempt_budget')
        self.assertEqual(report['tasks'][0]['attempt_outcomes'], ['visible_failed', 'repeated'])
        self.assertEqual(report['tasks'][1]['attempt_outcomes'], ['verified'])
        self.assertEqual(report['tasks'][1]['receipt']['holdout_tests'],1)
        self.assertEqual(report['usage']['calls'],3)
        self.assertEqual(report['usage']['input'],21)
        self.assertEqual(report['usage']['output'],9)
        ledger = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual(ledger['active'],0)
        self.assertEqual(ledger['totals']['calls'],4)
        self.assertEqual([run['state'] for run in ledger['runs'][1:]],['failed','failed','succeeded'])
        self.assertTrue(all(r['parent']==report['run_id'] for r in ledger['runs'][2:]))
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_batch_overlaps_only_include_verified_edits(self):
        hour = self.plan['tasks'][0]
        self.plan['tasks'].extend(dict(hour, name=name) for name in ('again', 'failed'))
        edit = dict(line=2, replacement='return (x + 1) % 24')
        with model_server([edit, dict(line=2, replacement='return x'), edit]) as port:
            out = self.invoke(self.plan, 'again', port, ['--also', 'failed', '--also', 'hour', '--attempts', '1'])
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        self.assertEqual(report['succeeded'], 2)
        self.assertEqual(report['usage']['calls'], 3)
        self.assertEqual(report['patch_overlaps'], [{'tasks': ['again', 'hour'], 'kind': 'same_line'}])
        self.assertIsNone(report['tasks'][1]['receipt'])
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def cross_file_fixture(self, expected=3, extra=''):
        suite = self.root/'checks/combined.py'
        suite.parent.mkdir(exist_ok=True)
        suite.write_text('import unittest, hour, step\nfrom pathlib import Path\n'
                         'assert len(list(Path(".").rglob("*.py"))) == 3\n'
                         'class Combined(unittest.TestCase):\n'
                         '    def test_hidden_sum(self):\n'
                         f'        self.assertEqual(hour.next_hour(23) + step.add_two(1), {expected})\n' + extra)
        self.plan['integration'] = dict(tasks=['hour', 'step'], test='checks/combined.py')
        self.plan['base'] = self.commit()
        return [dict(line=2, replacement='return (x + 1) % 24'), dict(line=2, replacement='return x + 2')]

    def test_grouped_direct_imports_preserve_pair_ambiguity(self):
        edits = self.cross_file_fixture()
        for task in self.plan['tasks']:
            source, test = self.root/task['file'], self.root/task['test']
            source.write_text(source.read_text() + 'UNIT = 1\n')
            name = task['symbol']
            names = f'UNIT, {name}' if name == 'next_hour' else f'{name}, UNIT'
            test.write_text(test.read_text().replace('import ' + name, 'import ' + names))
        self.plan['base'] = self.commit()
        flags = ['--also', 'step', '--verify-pair', '--preflight-integration']
        requests = []
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, port=port, extra=flags)
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertTrue(json.loads(out.stdout)['combined_patch'])
            self.assertFalse(git(self.root, 'status', '--porcelain'))
            step = (self.root/'test_step.py').read_text()
            single = step.replace(', UNIT', '')
            long_name = 'U' * 257
            source = self.root/'step.py'
            source.write_text(source.read_text() + long_name + ' = 1\n')
            tabbed = step.replace('from step import ', 'from step import\t')
            for approved, other in [(step, single), (single, step), (single, step.replace('UNIT', long_name)),
                                    (step, tabbed)]:
                (self.root/'test_step.py').write_text(approved)
                (self.root/'step_test.py').write_text(other)
                self.plan['base'] = self.commit()
                duplicate = self.invoke(self.plan, port=port, extra=flags)
                self.assertTrue(duplicate.returncode and not duplicate.stdout)
                self.assertIn('integration inputs unavailable', duplicate.stderr)
        self.assertEqual(len(requests), 2)

    def test_reviewed_pair_with_direct_boolean_assertions(self):
        edits = self.cross_file_fixture()
        for name, assertion in [('hour', 'self.assertFalse(next_hour(23))'),
                                ('step', 'self.assertTrue(add_two(-1))')]:
            path = self.root/f'test_{name}.py'
            path.write_text(path.read_text().split('self.assertEqual')[0] + assertion + chr(10))
        self.plan['base'] = self.commit()
        flags = ['--also', 'step', '--verify-pair', '--preflight-integration']
        requests = []
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, port=port, extra=flags)
            self.assertEqual(out.returncode, 0, out.stderr)
            result = json.loads(out.stdout)
            self.assertEqual(result['integration'], 'passed')
            self.assertTrue(result['combined_patch'])
            self.assertFalse(git(self.root, 'status', '--porcelain'))
            duplicate = (self.root/'test_hour.py').read_text().replace('next_hour(23))', 'next_hour(23) )')
            (self.root/'hour_test.py').write_text(duplicate)
            self.plan['base'] = self.commit()
            ambiguous = self.invoke(self.plan, port=port, extra=flags)
            self.assertTrue(ambiguous.returncode and not ambiguous.stdout)
            self.assertIn('integration inputs unavailable', ambiguous.stderr)
        self.assertEqual(len(requests), 2)
        for marker in ['test_hidden_sum', 'test_private_marker', 'combined.py']:
            self.assertNotIn(marker, json.dumps(requests))

    def test_preflight_timeout_and_interrupt_finish_only_the_parent(self):
        self.cross_file_fixture()
        # Hold Git's first read open in this disposable fixture only.
        config = self.root/'.git/config'
        config.rename(config.with_suffix('.original'))
        os.mkfifo(config)
        requests = []
        with model_server([], requests=requests) as port:
            for cancel in (False, True):
                cmd = self.cli + ['repair', 'hour', '--also', 'step', '--verify-pair', '--preflight-integration',
                                  '--repo', self.root, '--plan-stdin', '--model', 'fixture', '--port', str(port),
                                  '--timeout-secs', '10' if cancel else '1']
                with subprocess.Popen(cmd, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE) as child:
                    child.stdin.write(json.dumps(self.plan))
                    child.stdin.close()
                    child.stdin = None
                    try:
                        if cancel:
                            deadline = time.monotonic() + 4
                            while True:
                                try:
                                    writer = os.open(config, os.O_WRONLY | os.O_NONBLOCK)
                                    break
                                except OSError:
                                    if time.monotonic() >= deadline:
                                        raise
                                    time.sleep(.01)
                            try:
                                child.send_signal(signal.SIGINT)
                                stdout, stderr = child.communicate(timeout=4)
                            finally:
                                os.close(writer)
                        else:
                            stdout, stderr = child.communicate(timeout=5)
                    finally:
                        if child.poll() is None:
                            child.kill()
                self.assertNotEqual(child.returncode, 0)
                self.assertFalse(stdout)
                self.assertIn('interrupted' if cancel else 'preflight timed out', stderr)
                status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
                self.assertEqual(status['active'], 0)
                self.assertEqual(status['totals']['calls'], 0)
                self.assertEqual([r['state'] for r in status['runs']], ['failed', 'cancelled'] if cancel else ['failed'])
        self.assertFalse(requests)

    def test_preflight_requires_explicit_cross_file_pair(self):
        self.pair_fixture()
        for flags in [[], ['--also', 'step'], ['--also', 'step', '--verify-pair']]:
            out = self.invoke(self.plan, extra=[*flags, '--preflight-integration'])
            self.assertNotEqual(out.returncode, 0)
        self.assertFalse(json.loads(subprocess.check_output(self.cli+['status'], timeout=5))['runs'])

    def test_preflight_stops_before_dispatch_without_disclosing_inputs(self):
        edits = self.cross_file_fixture()
        args = ['--also', 'hour', '--verify-pair', '--preflight-integration']
        (self.root/'oversize.py').write_bytes(b'x' * 16385)
        self.plan['base'] = self.commit()
        (self.root/'untracked.py').write_text('x = 1')
        requests = []
        with model_server(edits[::-1], requests=requests) as port:
            for change in [dict(test='untracked.py'), dict(private_modules=['untracked.py']),
                           dict(test='oversize.py'), dict(private_modules=['oversize.py']), {}]:
                plan = dict(self.plan, integration=dict(self.plan['integration'], **change))
                if not change:
                    plan['base'] = '0' * len(plan['base'])
                out = self.invoke(plan, 'step', port, args)
                self.assertNotEqual(out.returncode, 0)
                self.assertFalse(out.stdout)
                self.assertIn('integration inputs unavailable', out.stderr)
                self.assertNotIn('.py', out.stderr)
            self.assertFalse(requests)
            status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
            self.assertEqual(status['active'], 0)
            self.assertEqual(status['totals']['calls'], 0)
            self.assertEqual(len(status['runs']), 5)
            (self.root/'checks/combined.py').write_text('dirty checkout')
            out = self.invoke(self.plan, 'step', port, args)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['integration'], 'passed')
        self.assertEqual(len(requests), 2)
        for marker in ['combined.py', 'dirty checkout', 'test_hidden_sum']:
            self.assertNotIn(marker, json.dumps(requests) + out.stdout + out.stderr)

    def test_preflight_checks_each_independent_suite_and_its_modules(self):
        self.cross_file_fixture()
        (self.root/'oversized.py').write_bytes(b'x' * 16385)
        self.plan['base'] = self.commit()
        (self.root/'untracked.py').write_text('private_marker')
        requests = []
        with model_server([], requests=requests) as port:
            for first, second in [('hour', 'step'), ('step', 'hour')]:
                for missing in ('untracked.py', 'oversized.py'):
                    for change in (dict(holdout=missing), dict(holdout_modules=[missing])):
                        tasks = [dict(t, **change) if t['name'] == 'step' else t for t in self.plan['tasks']]
                        out = self.invoke(dict(self.plan, tasks=tasks), first, port,
                                          ['--also', second, '--verify-pair', '--preflight-integration'])
                        self.assertTrue(out.returncode and not out.stdout)
                        self.assertIn('integration inputs unavailable', out.stderr)
                        self.assertNotIn('.py', out.stderr)
        self.assertFalse(requests)
        status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertFalse(status['active'] or any(status['totals'].values()))
        self.assertEqual([(r['label'], r['state']) for r in status['runs']], [('repair_batch', 'failed')] * 8)

    def test_preflight_checks_committed_source_and_visible_test_blobs(self):
        self.cross_file_fixture()
        source, test = self.root/'step.py', self.root/'test_step.py'
        original, suite = source.read_bytes(), test.read_bytes()
        requests = []
        with model_server([], requests=requests) as port:
            for body, tests in [(original.rstrip(b'\n'), suite), (original + b'\n'*299, suite),
                                (original, suite + b'\n'*16384), (original, suite + b'#\r\n')]:
                source.write_bytes(body)
                test.write_bytes(tests)
                self.plan['base'] = self.commit()
                source.write_bytes(original)
                test.write_bytes(suite)
                for first, second in [('hour', 'step'), ('step', 'hour')]:
                    out = self.invoke(self.plan, first, port,
                                      ['--also', second, '--verify-pair', '--preflight-integration'])
                    self.assertTrue(out.returncode and not out.stdout)
                    self.assertIn('integration inputs unavailable', out.stderr)
                    self.assertNotIn('.py', out.stderr)
        self.assertFalse(requests)
        status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertFalse(status['active'] or any(status['totals'].values()))
        self.assertEqual([(r['label'], r['state']) for r in status['runs']], [('repair_batch', 'failed')] * 8)

    def test_preflight_checks_both_pinned_links_before_starting_children(self):
        edits = self.cross_file_fixture()
        flags = ['--also', 'step', '--verify-pair']
        requests = []
        with model_server(edits, requests=requests) as port:
            def reject(plan):
                out = self.invoke(plan, port=port, extra=[*flags, '--preflight-integration'])
                self.assertTrue(out.returncode and not out.stdout)
                self.assertIn('integration inputs unavailable', out.stderr)
                self.assertNotIn('.py', out.stderr)

            first, second = self.plan['tasks']
            reject(dict(self.plan, tasks=[dict(first, symbol='other_hour'), second]))
            wrong = dict(self.plan, tasks=[first, dict(second, test='test_other.py')])
            reject(wrong)
            test = self.root/second['test']
            original = test.read_text()
            test.unlink()
            self.plan['base'] = self.commit()
            test.write_text(original)
            reject(self.plan)
            other = self.root/'step_test.py'
            other.write_text(original)
            self.plan['base'] = self.commit()
            other.unlink()
            reject(self.plan)
            self.assertFalse(requests)
            status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
            self.assertFalse(status['active'] or any(status['totals'].values()))
            self.assertEqual([(r['label'], r['state']) for r in status['runs']], [('repair_batch', 'failed')] * 4)

            # Without preflight the first task still runs before the ambiguous second task fails.
            out = self.invoke(self.plan, port=port, extra=flags)
            self.assertNotEqual(out.returncode, 0)
            self.assertEqual(json.loads(out.stdout)['succeeded'], 1)
            self.assertEqual(len(requests), 1)

    def test_reviewed_batch_restores_only_retries_and_keeps_patches_separate(self):
        bare = dict(line=2, replacement='0 if x == 23 else x + 1')
        second = dict(line=2, replacement='return x + 2')
        requests = []
        with model_server([bare, bare, second], requests=requests) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--record-experience'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        first = report['tasks'][0]
        self.assertEqual(first['attempt_outcomes'], ['invalid_edit', 'verified'])
        self.assertEqual(first['receipt']['holdout_checks'], 1)
        self.assertIn('+    return 0 if x == 23 else x + 1', first['receipt']['patch'])
        self.assertEqual((report['usage']['calls'], report['retries']), (3, 1))
        self.assertNotIn('combined_patch', report)
        self.assertNotIn('integration', report)
        self.assertNotIn('private_marker', json.dumps(requests))
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_single_task_still_requires_return_on_retry(self):
        bare = dict(line=2, replacement='0 if x == 23 else x + 1')
        with model_server([{}, bare]) as port:
            out = self.invoke(self.plan, port=port)
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)

    def test_batch_recovery_keeps_independent_checks_and_duplicate_accounting(self):
        wrong = dict(line=2, replacement='0 if x == 23 else 1')
        edits = [{}, wrong, wrong, dict(line=2, replacement='return (x + 1) % 24'),
                 dict(line=2, replacement='return x + 2')]
        with model_server(edits) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--attempts', '4', '--compact-repeats'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        first = report['tasks'][0]
        self.assertEqual(first['attempt_outcomes'], ['invalid_edit', 'independent_failed', 'repeated', 'verified'])
        self.assertEqual(first['receipt']['holdout_checks'], 2)
        self.assertEqual((report['usage']['calls'], report['retries'], report['compacted_retries']), (5, 3, 1))

    def test_pair_retry_recovers_bare_conditional_and_replays_verified_statement(self):
        _, second = self.cross_file_fixture()
        conditional = dict(line=2, replacement='0 if x == 23 else x + 1')
        requests = []
        with model_server([conditional, conditional, second], requests=requests) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        self.assertEqual(report['tasks'][0]['attempt_outcomes'], ['invalid_edit', 'verified'])
        self.assertEqual(report['integration'], 'passed')
        self.assertIn('+    return 0 if x == 23 else x + 1', report['combined_patch'])
        self.assertEqual((report['usage']['calls'], report['retries']), (3, 1))
        self.assertNotIn('private_marker', json.dumps(requests))
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_pair_retry_still_requires_safe_edit_and_independent_success(self):
        _, second = self.cross_file_fixture()
        wrong = dict(line=2, replacement='0 if x == 23 else 1')
        call = dict(line=2, replacement='0 if x == 23 else abs(x)')
        with model_server([{}, call, wrong, dict(wrong, replacement='return ' + wrong['replacement']), second]) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair', '--attempts', '4'])
        self.assertEqual(out.returncode, 1)
        report = json.loads(out.stdout)
        self.assertEqual(report['tasks'][0]['attempt_outcomes'],
                         ['invalid_edit', 'rejected', 'independent_failed', 'repeated'])
        self.assertEqual(report['integration'], 'skipped')
        self.assertNotIn('combined_patch', report)
        self.assertEqual(report['usage']['calls'], 5)

    def test_cross_file_authorization_is_exact(self):
        self.cross_file_fixture()
        args = ['--also', 'step', '--verify-pair']
        pair = self.plan['integration']
        for flags in [[], ['--also', 'step']]:
            self.assertNotEqual(self.invoke(self.plan, extra=flags).returncode, 0)
        for bad in [None, ['hour', 'step'], dict(pair, tasks=['hour', 'hour']),
                    dict(pair, tasks=['step', 'other']), dict(pair, tasks=['hour']), dict(pair, unknown=1)]:
            self.assertNotEqual(self.invoke(dict(self.plan, integration=bad), extra=args).returncode, 0)
        for path in ['../test.py', '/tmp/check.py', 'test_hour.py', 'src/STEP.py',
                     'HOUR/__init__.py', 'private_step.py', 'check.txt', 'bad.name.py']:
            plan = dict(self.plan, integration=dict(pair, test=path))
            self.assertNotEqual(self.invoke(plan, extra=args).returncode, 0)
        second = self.plan['tasks'][1]
        for change in [dict(file='hour.py'), dict(file='src/HOUR.py'), dict(file='hour/__init__.py'),
                       dict(shared_modules=['policy.py']), dict(holdout_modules=['checks/combined.py'])]:
            plan = dict(self.plan, tasks=[self.plan['tasks'][0], dict(second, **change)])
            self.assertNotEqual(self.invoke(plan, extra=args).returncode, 0)
        self.assertFalse(json.loads(subprocess.check_output(self.cli+['status'], timeout=5))['runs'])

    def test_cross_file_dependencies_require_separate_authorization(self):
        self.cross_file_fixture()
        args = ['--also', 'step', '--verify-pair']
        pair = self.plan['integration']
        for task in self.plan['tasks']:
            task['shared_modules'] = ['policy.py']
        self.plan['tasks'][0]['holdout_modules'] = ['caller.py']
        for shared in [[], ['Policy.py'], ['src/policy.py'], ['policy.py', 'policy.py']]:
            out = self.invoke(dict(self.plan, integration=dict(pair, shared_modules=shared)), extra=args)
            self.assertNotEqual(out.returncode, 0)
        pair['shared_modules'] = ['policy.py']
        for private in [['x.py', 'src/X.py'], ['src/caller.py'], ['policy/__init__.py'],
                        ['checks/combined.py'], ['PRIVATE_STEP.py'], ['src/HOUR.py'], ['test_hour.py'],
                        ['a.py','b.py','c.py','d.py'], ['../other.py'], ['a.txt']]:
            out = self.invoke(dict(self.plan, integration=dict(pair, private_modules=private)), extra=args)
            self.assertNotEqual(out.returncode, 0, private)
        self.assertFalse(json.loads(subprocess.check_output(self.cli+['status'], timeout=5))['runs'])

    def test_cross_file_shared_and_private_dependencies_are_pinned_and_isolated(self):
        edits = self.cross_file_fixture()
        shared = ['policy.py', 'limits.py']
        (self.root/'limits.py').write_text('HOURS = 24\n')
        (self.root/'policy.py').write_text('from limits import HOURS\n# policy_marker\n')
        edits[0]['replacement'] = 'return (x + 1) % HOURS'
        for i, task in enumerate(self.plan['tasks']):
            task['shared_modules'] = shared if i else shared[::-1]
            task['holdout_modules'] = [f'caller_{i}.py']
            source = self.root/task['file']
            source.write_text(source.read_text() + 'from policy import HOURS\n')
            (self.root/f'caller_{i}.py').write_text('from pathlib import Path\n'
                'assert len(list(Path(".").rglob("*.py"))) == 5\n')
            hidden = self.root/task['holdout']
            hidden.write_text(f'import caller_{i}\n' + hidden.read_text())
            visible = self.root/task['test']
            visible.write_text('from pathlib import Path\nassert len(list(Path(".").rglob("*.py"))) == 4\n' + visible.read_text())
        pair = self.plan['integration']
        pair.update(shared_modules=shared[::-1], private_modules=['workflow.py','fees.py'])
        (self.root/'fees.py').write_text('import step\ndef cost(): return step.add_two(1)\n')
        (self.root/'workflow.py').write_text('import hour, fees\ndef quote(): return hour.next_hour(23) + fees.cost()\n')
        suite = self.root/pair['test']
        suite.write_text(suite.read_text().replace('hour, step', 'workflow').replace('== 3', '== 7')
                         .replace('hour.next_hour(23) + step.add_two(1)', 'workflow.quote()'))
        self.plan['base'] = self.commit()
        for name in ['limits.py', 'workflow.py']:
            (self.root/name).write_text('dirty checkout')
        requests = []
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        self.assertEqual(report['integration'], 'passed')
        self.assertEqual(report['combined_patch'], ''.join(t['receipt']['patch'] for t in report['tasks']))
        self.assertEqual(len(requests), 2)
        for marker in ['workflow', 'quote(', 'fees', 'caller_', 'policy_marker', 'dirty checkout']:
            self.assertNotIn(marker, json.dumps(requests) + out.stdout + out.stderr)
        for name in ['limits.py', 'workflow.py']:
            self.assertEqual((self.root/name).read_text(), 'dirty checkout')

    def test_cross_file_integration_requires_modules_on_both_runs(self):
        edits = self.cross_file_fixture(extra='if hour.next_hour(23) != 0:\n    import wrapper\n')
        suite = self.root/'checks/combined.py'
        suite.write_text(suite.read_text().replace('== 3', '== 4'))
        (self.root/'wrapper.py').write_text('x = 1\n')
        self.plan['base'] = self.commit()
        for module in ['missing.py', 'wrapper.py']:
            self.plan['integration']['private_modules'] = [module]
            with model_server(edits) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
            self.assertNotEqual(out.returncode, 0)
            report = json.loads(out.stdout)
            self.assertEqual(report['succeeded'], 2)
            self.assertEqual(report['integration'], 'error')
            self.assertNotIn('combined_patch', report)

    def test_cross_file_replays_both_patches_privately_in_either_order(self):
        edits = self.cross_file_fixture()
        for path in ['hour.py', 'step.py', 'checks/combined.py']:
            (self.root/path).write_text('dirty checkout')
        for first, second in [('hour', 'step'), ('step', 'hour')]:
            requests = []
            with model_server(edits, requests=requests) as port:
                out = self.invoke(self.plan, first, port, ['--also', second, '--verify-pair'])
            self.assertEqual(out.returncode, 0, out.stderr)
            report = json.loads(out.stdout)
            self.assertEqual(report['integration'], 'passed')
            self.assertEqual(report['combined_patch'], ''.join(t['receipt']['patch'] for t in report['tasks']))
            self.assertEqual(report['usage']['calls'], 2)
            self.assertEqual(len(requests), 2)
            for marker in ['combined.py', 'test_hidden_sum', 'dirty checkout', 'private_marker']:
                self.assertNotIn(marker, json.dumps(requests) + out.stdout + out.stderr)
            edits.reverse()
        for path in ['hour.py', 'step.py', 'checks/combined.py']:
            self.assertEqual((self.root/path).read_text(), 'dirty checkout')

    def test_cross_file_rejects_conflicts_and_changed_or_incomplete_suites(self):
        edits = self.cross_file_fixture(expected=4)
        path = self.root/'checks/combined.py'
        original = path.read_text()
        changed = original + ('if hour.next_hour(23) == 0:\n'
                              '    Combined.test_other = Combined.test_hidden_sum\n'
                              '    del Combined.test_hidden_sum\n')
        unused = original.replace('hour, step', 'hour').replace('step.add_two(1)', '4')
        for contents, expected in [(original, 'failed'), (changed, 'error'), (unused, 'error'), (None, 'error')]:
            if contents is None:
                path.unlink()
            elif contents != original:
                path.write_text(contents)
            if contents != original:
                self.plan['base'] = self.commit()
            with model_server(edits) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
            self.assertNotEqual(out.returncode, 0)
            report = json.loads(out.stdout)
            self.assertEqual(report['succeeded'], 2)
            self.assertEqual(report['integration'], expected)
            self.assertNotIn('combined_patch', report)
            self.assertNotIn('test_hidden_sum', out.stdout + out.stderr)

    def pair_fixture(self, extra=''):
        first, second = self.plan['tasks']
        second['file'] = first['file']
        (self.root/'step.py').unlink()
        (self.root/'hour.py').write_text('def next_hour(x):\n    return x + 1\n'
                                         'def add_two(x):\n    return x + 1\n')
        for key in ('test', 'holdout'):
            path = self.root/second[key]
            path.write_text(path.read_text().replace('from step', 'from hour'))
        with (self.root/first['holdout']).open('a') as suite:
            suite.write('from hour import add_two\n' + extra)
        self.plan['base'] = self.commit()
        return [dict(line=2, replacement='return (x + 1) % 24'), dict(line=4, replacement='return x + 2')]

    def test_pair_requires_two_different_functions_in_one_module(self):
        args = ['--also', 'step', '--verify-pair']
        for extra in [args, args + ['--record-experience'], ['--verify-pair']]:
            self.assertNotEqual(self.invoke(self.plan, extra=extra).returncode, 0)
        self.pair_fixture()
        self.plan['tasks'].append(dict(self.plan['tasks'][0], name='again'))
        for extra in [args + ['--also', 'again'], ['--also', 'again', '--verify-pair']]:
            self.assertNotEqual(self.invoke(self.plan, extra=extra).returncode, 0)
        self.plan['tasks'][0]['shared_modules'] = ['policy.py']
        self.assertNotEqual(self.invoke(self.plan, extra=args).returncode, 0)
        self.assertFalse(json.loads(subprocess.check_output(self.cli+['status'], timeout=5))['runs'])

    def test_pair_pins_shared_modules_and_keeps_downstream_suites_separate(self):
        edits = self.pair_fixture()
        shared = ['policy.py', 'limits.py']
        (self.root/'policy.py').write_text('from limits import HOURS\n# policy_marker\n')
        (self.root/'limits.py').write_text('HOURS = 24\n')
        source = self.root/'hour.py'
        source.write_text(source.read_text() + 'from policy import HOURS\n')
        edits[0]['replacement'] = 'return (x + 1) % HOURS'
        for i, task in enumerate(self.plan['tasks']):
            task['shared_modules'] = shared[::-1] if i else shared
            task['holdout_modules'] = [f'caller_{i}.py']
            (self.root/f'caller_{i}.py').write_text(
                'from pathlib import Path\nfrom hour import next_hour, add_two\n'
                f'assert not Path("caller_{1-i}.py").exists()\n'
                'def downstream():\n    return next_hour(23) + add_two(1)\n')
            test = self.root/task['test']
            test.write_text('from pathlib import Path\nassert len(list(Path(".").glob("*.py"))) == 4\n' + test.read_text())
            holdout = self.root/task['holdout']
            holdout.write_text(f'from caller_{i} import downstream\n' + holdout.read_text())
        self.plan['base'] = self.commit()
        for conflict in [False, True]:
            if conflict:
                # The first task alone sees 0 + 2. The combined source returns 0 + 3.
                path = self.root/self.plan['tasks'][0]['holdout']
                path.write_text(path.read_text() + 'class Downstream(unittest.TestCase):\n'
                                '    def test_combined(self):\n        self.assertEqual(downstream(), 2)\n')
                self.plan['base'] = self.commit()
            (self.root/'limits.py').write_text('HOURS = 25\n')
            requests = []
            with model_server(edits, requests=requests) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
            report = json.loads(out.stdout)
            self.assertEqual(bool(out.returncode), conflict)
            self.assertEqual(report['succeeded'], 2)
            self.assertEqual(report['integration'], 'failed' if conflict else 'passed')
            self.assertEqual('combined_patch' in report, not conflict)
            self.assertEqual(len(requests), 2)
            for marker in ['caller_', 'downstream', 'policy_marker', 'private_marker']:
                self.assertNotIn(marker, json.dumps(requests) + out.stdout + out.stderr)
            self.assertEqual((self.root/'limits.py').read_text(), 'HOURS = 25\n')
            (self.root/'limits.py').write_text('HOURS = 24\n')

    def test_pair_rejects_missing_unused_and_mismatched_dependencies(self):
        self.pair_fixture()
        first, second = self.plan['tasks']
        args = ['--also', 'step', '--verify-pair']
        first['shared_modules'] = ['policy.py']
        second['shared_modules'] = ['other.py']
        out = self.invoke(self.plan, extra=args)
        self.assertIn('identical shared paths', out.stderr)
        second['shared_modules'] = first['shared_modules']
        first['holdout_modules'] = ['src/POLICY.py']
        self.assertIn('private module', self.invoke(self.plan, extra=args).stderr)
        first['holdout_modules'] = []
        for present in [False, True]:
            if present:
                (self.root/'policy.py').write_text('HOURS = 24\n')
                self.plan['base'] = self.commit()
            out = self.invoke(self.plan, extra=args)
            self.assertNotEqual(out.returncode, 0)
            report = json.loads(out.stdout)
            self.assertEqual(report['integration'], 'skipped')
            self.assertNotIn('combined_patch', report)
            self.assertEqual(report['usage']['calls'] + report['usage']['unreported_calls'], 0)

    def test_pair_replays_adjacent_edits_and_skips_partial_results(self):
        edits = self.pair_fixture()
        for invalid in [False, True]:
            if invalid:
                edits[1]['replacement'] = 'return x'
            with model_server(edits) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair', '--attempts', '1'])
            self.assertEqual(bool(out.returncode), invalid, out.stderr)
            report = json.loads(out.stdout)
            self.assertEqual(report['integration'], 'skipped' if invalid else 'passed')
            self.assertEqual('combined_patch' in report, not invalid)
            if not invalid:
                self.assertEqual(report['combined_patch'].count('@@ -'), 1)
            self.assertEqual(report['usage']['calls'], 2)
            self.assertEqual(len(report['patch_overlaps']), 0 if invalid else 1)
            self.assertNotIn('test_private_marker', out.stdout)
            self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_pair_tab_indentation_in_both_orders(self):
        edits = self.pair_fixture()
        path = self.root/'hour.py'
        path.write_text(path.read_text().replace('    return', '\treturn'))
        self.plan['base'] = self.commit()
        patches = []
        for first, second in [('hour', 'step'), ('step', 'hour')]:
            reports = []
            for flags in [[], ['--verify-pair']]:
                with model_server(edits) as port:
                    out = self.invoke(self.plan, first, port, ['--also', second, *flags])
                self.assertEqual(out.returncode, 0, out.stderr)
                reports.append(json.loads(out.stdout))
            plain, pair = reports
            self.assertEqual(pair['integration'], 'passed')
            self.assertNotIn('combined_patch', plain)
            patches.append(pair['combined_patch'])
            self.assertEqual(patches[-1].count('+\treturn '), 2)
            self.assertEqual(plain['usage'], pair['usage'])
            for original, verified in zip(plain['tasks'], pair['tasks']):
                self.assertEqual(original['usage'], verified['usage'])
                self.assertEqual(original['receipt'] | {'run_id': verified['run_id']}, verified['receipt'])
                self.assertIn('+\treturn ', verified['receipt']['patch'])
            edits.reverse()
        self.assertEqual(patches[0], patches[1])

    def test_pair_patch_replays_on_the_original_without_exposing_gap_or_holdout(self):
        edits = self.pair_fixture()
        path = self.root/'hour.py'
        source = path.read_text().replace('def add_two', '\n\n\n# unseen_gap\n\n\n\ndef add_two')
        path.write_text(source)
        self.plan['base'] = self.commit()
        path.write_text('uncommitted')
        edits[1]['line'] += 7
        with model_server(edits) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
        self.assertEqual(out.returncode, 0, out.stderr)
        patch = json.loads(out.stdout)['combined_patch']
        self.assertEqual(patch.count('@@ -'), 2)
        self.assertNotIn('unseen_gap', patch)
        self.assertNotIn('test_private_marker', patch)
        with tempfile.TemporaryDirectory() as tmp:
            git(tmp, 'init', '-q', '--template=')
            copy = Path(tmp)/'hour.py'
            copy.write_text(source)
            subprocess.run(['git', 'apply', '-'], cwd=tmp, input=patch, text=True, check=True, timeout=5)
            expected = source.replace('return x + 1', edits[0]['replacement'], 1)
            self.assertEqual(copy.read_text(), expected.replace('return x + 1', edits[1]['replacement']))
        self.assertEqual(path.read_text(), 'uncommitted')

    def test_pair_catches_independent_regression_only_when_requested(self):
        edits = self.pair_fixture('if add_two(1) == 3 and next_hour(23) == 0:\n'
                                  '    Checks.test_private_marker = lambda self: self.fail()\n')
        for verify in [False, True]:
            with model_server(edits) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also', 'step'] + (['--verify-pair'] if verify else []))
            report = json.loads(out.stdout)
            self.assertEqual(bool(out.returncode), verify)
            self.assertEqual(report['succeeded'], 2)
            self.assertEqual(report.get('integration'), 'failed' if verify else None)
            self.assertNotIn('combined_patch', report)
            self.assertEqual(report['usage']['calls'], 2)
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual([r['state'] for r in status['runs'][-3:]], ['failed','succeeded','succeeded'])

    def test_pair_detects_changed_suite_identity(self):
        edits = self.pair_fixture('if add_two(1) == 3 and next_hour(23) == 0:\n'
                                  '    Checks.test_other = Checks.test_private_marker\n'
                                  '    del Checks.test_private_marker\n')
        with model_server(edits) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--verify-pair'])
        self.assertNotEqual(out.returncode, 0)
        self.assertEqual(json.loads(out.stdout)['integration'], 'error')
        self.assertNotIn('combined_patch', json.loads(out.stdout))

    def test_pair_interrupt_and_stale_head_withhold_output(self):
        edits = self.pair_fixture('if add_two(1) == 3 and next_hour(23) == 0:\n'
                                  '    import time\n    time.sleep(2)\n')
        self.check_pair_interruption(edits)

    def test_cross_file_interrupt_and_stale_head_withhold_output(self):
        edits = self.cross_file_fixture(extra='if hour.next_hour(23) == 0:\n    import time\n    time.sleep(2)\n')
        self.check_pair_interruption(edits)

    def check_pair_interruption(self, edits):
        for action in ['interrupt', 'stale']:
            with model_server(edits) as port:
                command = self.cli + ['repair', 'hour', '--also', 'step', '--verify-pair', '--repo', self.root,
                                      '--plan-stdin', '--model', 'fixture', '--port', str(port)]
                with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE, text=True) as child:
                    child.stdin.write(json.dumps(self.plan))
                    child.stdin.close()
                    child.stdin = None
                    deadline = time.monotonic() + 10
                    while time.monotonic() < deadline and child.poll() is None:
                        time.sleep(0.1)
                        runs = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))['runs']
                        if [r['state'] for r in runs[-3:]] == ['running','succeeded','succeeded']:
                            break
                    else:
                        child.kill()
                        self.fail('pair verification did not start')
                    if action == 'interrupt':
                        child.send_signal(signal.SIGINT)
                    else:
                        (self.root/'marker.py').write_text('changed = True\n')
                        self.commit()
                    out, err = child.communicate(timeout=10)
            self.assertTrue(child.returncode and not out)
            self.assertIn('interrupted' if action == 'interrupt' else 'HEAD changed', err)
            status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
            self.assertEqual(status['active'], 0)
            self.assertEqual(status['runs'][-3]['state'], 'cancelled' if action == 'interrupt' else 'failed')

    def test_batch_success_and_missing_usage(self):
        edits = [dict(line=2, replacement='return (x + 1) % 24'), dict(line=2, replacement='return x + 2')]
        for complete in [True, False]:
            with model_server(edits, report_usage=complete) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also','step'])
            self.assertEqual(out.returncode == 0, complete)
            report = json.loads(out.stdout)
            self.assertEqual(report['usage']['unreported_calls'], 0 if complete else 2)
            self.assertEqual(report['patch_overlaps'], [])
            self.assertEqual(report['succeeded'], 2 if complete else 0)
            for item in report['tasks']:
                self.assertEqual(item['state'], 'succeeded' if complete else 'failed')
                self.assertEqual(bool(item['receipt']), complete)
                self.assertEqual(item['failure_reason'], None if complete else 'missing_usage')
                self.assertEqual(item['attempt_outcomes'], ['verified' if complete else 'missing_usage'])
                self.assertGreaterEqual(item['elapsed_ms'], 0)

    def test_batch_head_change_withholds_earlier_patch(self):
        def edits():
            yield dict(line=2, replacement='return (x + 1) % 24')
            (self.root/'other.py').write_text('changed = True\n')
            self.commit()
            yield dict(line=2, replacement='return x + 2')
        with model_server(edits()) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--record-experience'])
        self.assertFalse(self.experience()['batches'])
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('HEAD changed', out.stderr)
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual([r['state'] for r in status['runs']], ['failed', 'succeeded', 'failed'])
        self.assertEqual(status['totals']['calls'], 2)

    def test_interrupt_stops_the_active_repair_and_skips_the_rest(self):
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            listener.listen()
            listener.settimeout(10)
            command = self.cli + ['repair', 'hour', '--also', 'step', '--record-experience', '--repo', self.root,
                                  '--plan-stdin', '--model', 'fixture', '--port', str(listener.getsockname()[1])]
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True) as child:
                try:
                    child.stdin.write(json.dumps(self.plan))
                    child.stdin.close()
                    child.stdin = None
                    conn, _ = listener.accept()
                    with conn:
                        child.send_signal(signal.SIGINT)
                        out, _ = child.communicate(timeout=10)
                finally:
                    if child.poll() is None:
                        child.kill()
        self.assertNotEqual(child.returncode, 0)
        report = json.loads(out)
        self.assertEqual(report['patch_overlaps'], [])
        self.assertEqual((report['cancelled'], report['skipped'], report['succeeded']), (1, 1, 0))
        self.assertEqual(report['usage']['unreported_calls'], 1)
        self.assertEqual(report['tasks'][0]['attempt_outcomes'], ['incomplete'])
        self.assertEqual([t['state'] for t in report['tasks']], ['cancelled'])
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual([r['state'] for r in status['runs']], ['cancelled', 'cancelled'])
        self.assertFalse(self.experience()['batches'])

    def test_batch_timeout_preserves_usage_and_next_deadline(self):
        with model_server([STALL, dict(line=2, replacement='return x + 2')]) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--timeout-secs', '2'])
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        first, second = report['tasks']
        events = json.loads(subprocess.check_output(self.cli + ['events'], timeout=5))
        gaps = [e for e in events if e['kind'] == 'usage_missing']
        self.assertEqual([(e['run_id'], e['call_id']) for e in gaps], [(first['run_id'], '1')])
        replay = json.loads(subprocess.check_output(self.cli + ['status', '--at', str(gaps[0]['seq'])], timeout=5))
        self.assertEqual(replay['totals']['unreported_calls'], 1)
        self.assertEqual(first['failure_reason'], 'timeout')
        self.assertEqual(first['attempt_outcomes'], ['incomplete'])
        self.assertIsNone(first['receipt'])
        self.assertEqual(first['usage']['unreported_calls'], 1)
        self.assertEqual(second['state'], 'succeeded')
        self.assertEqual(second['receipt']['holdout_tests'], 1)
        self.assertEqual(report['usage']['calls'], 1)
        self.assertEqual(report['usage']['unreported_calls'], 1)
        self.assertEqual(report['retries'], 0)
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['active'], 0)
        self.assertEqual(ledger['totals'], report['usage'])
        self.assertEqual([r['state'] for r in ledger['runs']], ['failed', 'failed', 'succeeded'])

    def test_batch_attempts_preserve_order_without_diagnostics(self):
        edits = [{}, dict(line=2, replacement='return abs(x)'),
                 dict(line=2, replacement='return 0'),
                 dict(line=2, replacement='return (x + 1) % 24'),
                 dict(line=2, replacement='return x + 2')]
        with model_server(edits) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--attempts', '4'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        self.assertEqual(report['tasks'][0]['attempt_outcomes'],
                         ['invalid_edit', 'rejected', 'independent_failed', 'verified'])
        self.assertEqual(report['retries'], 3)
        self.assertEqual(report['usage']['calls'], 5)
        for marker in ['private_marker', 'private_hour', 'abs(x)', 'return 0']:
            self.assertNotIn(marker, out.stdout)

    def test_unchanged_edits_spend_attempts_without_checks_or_compaction(self):
        unchanged = dict(line=2, replacement='return x + 1')
        edits = [unchanged, unchanged, dict(line=2, replacement='  return x + 1'),
                 dict(line=2, replacement='return (x + 1) % 24'),
                 dict(line=1, replacement='return x + 1'), dict(line=2, replacement='\treturn x + 1'),
                 dict(line=2, replacement='return x'), dict(line=2, replacement='return x')]
        requests = []
        args = ['--also', 'step', '--attempts', '4', '--compact-repeats']
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, 'hour', port, args)
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        hour, step = report['tasks']
        self.assertEqual(hour['attempt_outcomes'], ['unchanged'] * 3 + ['verified'])
        self.assertEqual(hour['receipt']['candidate_checks'], 1)
        self.assertEqual(hour['receipt']['holdout_checks'], 1)
        self.assertEqual(step['attempt_outcomes'], ['invalid_edit', 'invalid_edit', 'visible_failed', 'repeated'])
        self.assertEqual(step['failure_reason'], 'attempt_budget')
        self.assertEqual((report['usage']['calls'], report['retries'], report['compacted_retries']), (8, 6, 0))
        self.assertEqual(len(requests[3]['messages']), 8)
        self.assertEqual(requests[1]['messages'][-1], requests[5]['messages'][-1])
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_unchanged_edits_respect_usage_and_output_limits(self):
        edit = dict(line=2, replacement='return x + 1')
        for known in [False, True]:
            with model_server([edit, edit], report_usage=known) as port:
                out = self.invoke(self.plan, 'hour', port, ['--also','step','--max-output-tokens','3'])
            self.assertNotEqual(out.returncode, 0)
            report = json.loads(out.stdout)
            self.assertEqual(report['usage']['unreported_calls'], 0 if known else 2)
            for task in report['tasks']:
                self.assertEqual(task['attempt_outcomes'], ['unchanged' if known else 'missing_usage'])
                self.assertEqual(task['failure_reason'], 'output_budget' if known else 'missing_usage')
                self.assertIsNone(task['receipt'])

    def test_no_attempt_for_selection_failure_or_exhausted_tokens(self):
        self.plan['tasks'][0]['symbol'] = 'absent'
        with model_server([dict(line=2, replacement='return x + 3')]) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--max-output-tokens', '3'])
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        first, second = report['tasks']
        self.assertEqual(first['failure_reason'], 'selection')
        self.assertEqual(first['attempt_outcomes'], [])
        self.assertEqual(second['failure_reason'], 'output_budget')
        self.assertEqual(second['attempt_outcomes'], ['visible_failed'])
        self.assertEqual(report['usage']['calls'], 1)
        self.assertEqual(report['retries'], 0)

    def test_caller_hints_preserve_ambiguity_and_limit_expansion(self):
        (self.root/'src').mkdir()
        (self.root/'src/hour.py').write_text('def next_hour(x):\n    return x\n')
        for i in range(9):
            (self.root/f'wrap{i}.py').write_text(
                f'from hour import next_hour\ndef show_{i}(x):\n    return next_hour(x)\n')
        self.commit()
        command = self.cli + ['locate', 'next_hour', '--repo', self.root, '--callers']
        result = json.loads(subprocess.check_output(command, timeout=15))
        trace = result['caller_trace']
        self.assertTrue(trace['truncated'])
        self.assertEqual(len(trace['edges']), 18)
        self.assertEqual({edge['file'] for edge in trace['edges']}, {'hour.py', 'src/hour.py'})
        self.assertEqual({edge['caller'] for edge in trace['edges']}, {f'show_{i}' for i in range(9)})
        self.assertEqual(len(result['candidates']), 2)
        self.assertFalse(trace['tests'])
        # Each lookup fits in isolation. The expansion shares the initial Git byte budget.
        for i in range(2):
            (self.root/f'volume{i}.py').write_text((f'show_{i} ' + 'x' * 310 + '\n') * 100)
        self.commit()
        out = subprocess.run(command, capture_output=True, timeout=15)
        self.assertTrue(out.returncode and not out.stdout)
        self.assertFalse((self.root.parent/'ledger').exists())

    def test_downstream_modules_reject_overfit_and_stay_private(self):
        # Both suites must remain isolated even during a batch retry.
        for name in ['hour', 'step']:
            test = self.root/f'test_{name}.py'
            test.write_text('from pathlib import Path\nassert len(list(Path(".").rglob("*.py"))) == 2\n' + test.read_text())
        path = self.root/'private_lib'
        path.mkdir()
        (path/'rate.py').write_text('from hour import next_hour\ndef quote(x):\n    return next_hour(x) * 7\n')
        (path/'cart.py').write_text('from private_lib.rate import quote\ndef charge(x):\n    return quote(x) + 3\n')
        (self.root/'private_hour.py').write_text(
            'from private_lib.cart import charge\nimport unittest\nclass Downstream(unittest.TestCase):\n'
            '    def test_private_marker(self):\n        self.assertEqual(charge(4), 38)\n')
        self.plan['base'] = self.commit()
        (path/'cart.py').write_text('dirty checkout\n')
        first = self.plan['tasks'][0]
        unapproved = self.invoke(self.plan)
        self.assertTrue(unapproved.returncode and not unapproved.stdout)
        self.assertIn('holdout baseline', unapproved.stderr)
        first['holdout_modules'] = ['private_lib/rate.py', 'private_lib/cart.py']
        edits = [dict(line=2, replacement='return 0'), dict(line=2, replacement='return (x + 1) % 24'),
                 dict(line=2, replacement='return x + 2')]
        requests = []
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step'])
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        task = report['tasks'][0]
        self.assertEqual(task['attempt_outcomes'], ['independent_failed', 'verified'])
        self.assertEqual(task['receipt']['holdout_checks'], 2)
        self.assertEqual(report['usage']['calls'], 3)
        self.assertEqual(report['succeeded'], 2)
        self.assertEqual(len(requests), 3)
        for marker in ['private_lib', 'charge(', 'quote(', 'private_marker', 'Downstream']:
            self.assertNotIn(marker, json.dumps(requests) + out.stdout + out.stderr)
        self.assertEqual((path/'cart.py').read_text(), 'dirty checkout\n')
        self.assertEqual(git(self.root, 'status', '--porcelain'), 'M private_lib/cart.py')

    def test_holdout_modules_validate_the_whole_plan_before_dispatch(self):
        for paths in [['../x.py'], ['/x.py'], ['bad.name.py'], ['hour.py'], ['TEST_hour.py'],
                      ['private_step.py'], ['src/step.py'], ['hour/__init__.py'], ['x.py', 'X.py'],
                      ['x.py', 'src/x/__init__.py'], [f'm{i}.py' for i in range(5)]]:
            self.plan['tasks'][1]['holdout_modules'] = paths
            out = self.invoke(self.plan)
            self.assertTrue(out.returncode and not out.stdout, paths)
        self.assertFalse(json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['runs'])

    def test_only_loaded_regular_pinned_holdout_modules_are_accepted(self):
        (self.root/'unused.py').write_text('value = 1\n')
        (self.root/'large.py').write_text('#' * 16385)
        (self.root/'link.py').symlink_to('unused.py')
        (self.root/'tool.py').write_text('value = 1\n')
        (self.root/'tool.py').chmod(0o755)
        self.plan['base'] = self.commit()
        (self.root/'untracked.py').write_text('value = 2\n')
        for module in ['unused.py', 'large.py', 'link.py', 'tool.py', 'untracked.py']:
            self.plan['tasks'][0]['holdout_modules'] = [module]
            out = self.invoke(self.plan)
            self.assertTrue(out.returncode and not out.stdout, module)
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['totals']['calls'] + ledger['totals']['unreported_calls'], 0)
        self.assertEqual(ledger['active'], 0)

    def test_candidate_cannot_skip_a_dependency_loaded_at_baseline(self):
        (self.root/'downstream.py').write_text('value = 1\n')
        (self.root/'private_hour.py').write_text(
            'from hour import next_hour\nimport unittest\n'
            'if next_hour(23) == 24:\n    import downstream\n'
            'class Checks(unittest.TestCase):\n    def test_value(self):\n'
            '        self.assertEqual(next_hour(4), 5)\n')
        self.plan['base'] = self.commit()
        self.plan['tasks'][0]['holdout_modules'] = ['downstream.py']
        with model_server([dict(line=2, replacement='return (x + 1) % 24')]) as port:
            out = self.invoke(self.plan, port=port)
        self.assertTrue(out.returncode and not out.stdout)
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['totals']['calls'], 1)
        self.assertEqual(ledger['runs'][0]['state'], 'failed')

    def test_repair_with_shared_policy_and_private_downstream_check(self):
        (self.root/'policy.py').write_text('HOURS = 24\n# shared file marker\n')
        (self.root/'hour.py').write_text('from policy import HOURS\ndef next_hour(x):\n    return x + 1\n')
        (self.root/'rates.py').write_text('from hour import next_hour\ndef price(x):\n    return next_hour(x) * 7\n')
        (self.root/'cart.py').write_text('from rates import price\ndef total(x):\n    return price(x) + 3\n')
        (self.root/'private_hour.py').write_text(
            'from cart import total\nimport unittest\nclass Hidden(unittest.TestCase):\n'
            '    def test_total(self):\n        self.assertEqual(total(4), 38)\n')
        self.plan['base'] = self.commit()
        policy = self.root/'policy.py'
        policy.write_text('HOURS = 25\n')
        first = self.plan['tasks'][0]
        first['holdout_modules'] = ['rates.py', 'cart.py']
        absent = self.invoke(self.plan)
        self.assertTrue(absent.returncode and not absent.stdout)
        first['shared_modules'] = ['policy.py']
        requests = []
        with model_server([dict(line=3, replacement='return (x + 1) % HOURS')], requests=requests) as port:
            out = self.invoke(self.plan, port=port)
        self.assertEqual(out.returncode, 0, out.stderr)
        receipt = json.loads(out.stdout)
        self.assertEqual(receipt['holdout_checks'], 1)
        self.assertEqual(receipt['file'], 'hour.py')
        self.assertIn('+    return (x + 1) % HOURS', receipt['patch'])
        self.assertEqual(policy.read_text(), 'HOURS = 25\n')
        self.assertEqual(len(requests), 1)
        self.assertIn('"line":3', requests[0]['messages'][0]['content'])
        for marker in ['shared file marker', 'from rates', 'from cart', 'test_total']:
            self.assertNotIn(marker, json.dumps(requests) + out.stdout)

    def test_shared_modules_respect_plan_wide_privacy_and_total_limit(self):
        first, second = self.plan['tasks']
        first['holdout_modules'] = ['private_lib.py']
        for paths in [['src/PRIVATE_LIB.py'], ['x.py', 'X.py'], ['step.py'], ['private_hour.py'],
                      ['../bad.py'], ['test_hour.py']]:
            second['shared_modules'] = paths
            out = self.invoke(self.plan)
            self.assertTrue(out.returncode and not out.stdout, paths)
        second['shared_modules'] = []
        first['shared_modules'] = [f'm{i}.py' for i in range(4)]
        self.assertNotEqual(self.invoke(self.plan).returncode, 0)
        self.assertFalse(json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['runs'])

    def test_shared_module_loaded_only_by_holdout_is_rejected(self):
        (self.root/'helper.py').write_text('value = 5\n')
        hidden = self.root/'private_hour.py'
        hidden.write_text('import helper\n' + hidden.read_text())
        self.plan['base'] = self.commit()
        self.plan['tasks'][0]['shared_modules'] = ['helper.py']
        out = self.invoke(self.plan)
        self.assertTrue(out.returncode and not out.stdout)
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['totals']['calls'] + ledger['totals']['unreported_calls'], 0)

    def test_schema_example_tracks_only_the_approved_return(self):
        source = ('def helper(x):\n    return x + 1\n'
                  'def add_two(x):\n    """A misleading example.\n    return 23\n    """\n'
                  '    def nested(x):\n        return x - 1\n'
                  '    class Local:\n        def read(self):\n            return 12\n'
                  '    if x >= 0:\n        return x + 1  # current policy\n')
        (self.root/'step.py').write_text(source)
        self.plan['base'] = self.commit()
        requests = []
        with model_server([dict(line=2, replacement='return x + 2'),
                           dict(line=13, replacement='return x + 2')], requests=requests) as port:
            out = self.invoke(self.plan, 'step', port)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['attempts'], 2)
        self.assertEqual(len(requests), 2)
        for request in requests:
            self.assertIn('"line":13', request['messages'][0]['content'])
        self.assertNotIn('private_marker', json.dumps(requests))
        self.assertNotIn('return_line', out.stdout)
        self.assertFalse(git(self.root, 'status', '--porcelain'))

    def test_schema_example_skips_mismatched_source_encoding(self):
        # Python interprets the UTF-8 bytes as Latin-1 before computing AST offsets.
        (self.root/'step.py').write_bytes(
            '# coding: latin-1\ndef add_two(x):\n    return len("éé");x=2\n'.encode('utf-8'))
        self.plan['base'] = self.commit()
        requests = []
        with model_server([{}], requests=requests) as port:
            out = self.invoke(self.plan, 'step', port, ['--attempts', '1'])
        self.assertTrue(out.returncode and not out.stdout)
        self.assertEqual(len(requests), 1, out.stderr)
        self.assertIn('"line":2', requests[0]['messages'][0]['content'])

    def test_schema_example_falls_back_for_ambiguous_or_partial_lines(self):
        for body in [' return x + 1', '\n    return (\n        x + 1\n    )',
                     '\n    return x + 1; x = 2', '\n    pass']:
            with self.subTest(body=body):
                (self.root/'step.py').write_text('# header\n# context\ndef add_two(x):' + body + '\n')
                self.plan['base'] = self.commit()
                requests = []
                with model_server([{}], requests=requests) as port:
                    out = self.invoke(self.plan, 'step', port, ['--attempts', '1'])
                self.assertTrue(out.returncode and not out.stdout)
                self.assertEqual(len(requests), 1, out.stderr)
                self.assertIn('"line":2', requests[0]['messages'][0]['content'])

    def test_branch_hint_only_observes_the_visible_baseline(self):
        # Visible and independent examples reach opposite branches. A wrong line
        # must still be rejected, without profiling the patch or private checks.
        (self.root/'step.py').write_text(
            'def other(x):\n    return x\n'
            'def add_two(x):\n    if x < 2:\n        return x + 1\n    return x + 2\n')
        hidden = self.root/'private_step.py'
        hidden.write_text(hidden.read_text().replace('        self.assertEqual',
            '        import sys\n        if sys.getprofile() is not None: raise RuntimeError\n        self.assertEqual'))
        visible = self.root/'test_step.py'
        visible.write_text(visible.read_text().replace('        self.assertEqual',
            '        import sys\n        if add_two(1) == 3:\n            self.assertIsNone(sys.getprofile())\n'
            '        self.assertEqual'))
        (self.root/'spec').mkdir()
        visible.rename(self.root/'spec/test_step.py')
        self.plan['tasks'][1]['test'] = 'spec/test_step.py'
        self.plan['base'] = self.commit()
        requests = []
        edits = [dict(line=6, replacement='return x + 3'), dict(line=5, replacement='return x + 2')]
        with model_server(edits, requests=requests) as port:
            out = self.invoke(self.plan, 'step', port)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['attempts'], 2)
        self.assertEqual(len(requests), 2)
        self.assertIn('"line":5', requests[0]['messages'][0]['content'])
        self.assertNotIn('private_marker', json.dumps(requests))

    def test_branch_hint_fallbacks(self):
        source = ('def add_two(x):\n    def inner(y):\n        return y\n'
                  '    if x < 0:\n        return 0\n    return inner(x) + 1\n')
        visible = self.root/'test_step.py'
        original = visible.read_text()
        for prefix, setup, line in [
            ('', '', 6),
            ('', 'add_two(-1)', 2),
            ('', 'with self.assertRaises(TypeError): add_two(None)', 2),
            ('', 'for i in range(10000): abs(i)', 2),
            ('def identity(f):\n    return f\n@identity\n', '', 2),
        ]:
            with self.subTest(setup=setup, prefix=prefix):
                (self.root/'step.py').write_text(prefix + source)
                visible.write_text(original.replace('        self.assertEqual',
                    f'        {setup}\n        self.assertEqual'))
                self.plan['base'] = self.commit()
                requests = []
                with model_server([{}], requests=requests) as port:
                    out = self.invoke(self.plan, 'step', port, ['--attempts', '1'])
                self.assertTrue(out.returncode and not out.stdout)
                self.assertEqual(len(requests), 1, out.stderr)
                self.assertIn(f'"line":{line},', requests[0]['messages'][0]['content'])

    def experience(self, *options):
        return json.loads(subprocess.check_output(
            self.cli + ['experience', '--repo', self.root, *options], timeout=5))

    def test_by_batch_never_initializes_a_missing_ledger(self):
        path = self.root.parent/'missing'/'ledger'
        out = subprocess.run([self.cli[0], '--db', path, 'experience', '--repo', self.root, '--by-batch'],
                             capture_output=True, timeout=5)
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
        self.assertFalse(path.parent.exists())

    def test_experience_only_tracks_delivered_opted_in_batches(self):
        self.assertNotEqual(self.invoke(self.plan, extra=['--record-experience']).returncode, 0)
        hour = dict(line=2, replacement='return (x + 1) % 24')
        step = dict(line=2, replacement='return x + 2')
        args = ['--also', 'step']
        with model_server([hour, step]) as port:
            self.assertEqual(self.invoke(self.plan, 'hour', port, args).returncode, 0)
        self.assertFalse(self.experience()['batches'])
        args.append('--record-experience')
        with model_server([{}, hour, {}, {}]) as port:
            out = self.invoke(self.plan, 'hour', port, args)
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        history = self.experience()
        self.assertEqual(history['batches'], [report['run_id']])
        self.assertEqual(history['usage'], report['usage'])
        self.assertEqual((history['succeeded'], history['failed'], history['retries']), (1, 1, 2))
        self.assertEqual((history['recovered_after_retry'], history['failed_after_retry']), (1, 1))
        with model_server([hour, step], report_usage=False) as port:
            out = self.invoke(self.plan, 'hour', port, args)
        self.assertNotEqual(out.returncode, 0)
        history = self.experience()
        self.assertEqual(history['batches'], [json.loads(out.stdout)['run_id'], report['run_id']])
        self.assertEqual(history['usage']['calls'], 4)
        self.assertEqual(history['usage']['unreported_calls'], 2)
        self.assertEqual(history['failed'], 3)
        self.assertNotIn('by_batch', history)
        detail = self.experience('--by-batch')
        rows = detail.pop('by_batch')
        self.assertEqual(detail, history)
        self.assertEqual([row['batches'] for row in rows], [[i] for i in history['batches']])
        self.assertEqual(rows[0]['usage'], json.loads(out.stdout)['usage'])
        self.assertEqual(rows[1]['usage'], report['usage'])
        for field in ('succeeded', 'failed', 'failed_without_call', 'retries',
                      'recovered_after_retry', 'failed_after_retry'):
            self.assertEqual(sum(row[field] for row in rows), history[field])
        for field, total in history['usage'].items():
            self.assertEqual(sum(row['usage'][field] for row in rows), total)
        for marker in ('hour', 'step', 'fixture', 'patch', 'private_marker', 'return ', str(self.root)):
            self.assertNotIn(marker, json.dumps(rows))
        replay = self.experience('--by-batch', '--retry-limits')
        self.assertEqual(replay.pop('by_batch'), rows)
        self.assertEqual(replay, self.experience('--retry-limits'))
        denied = subprocess.run(self.cli + ['experience', '--repo', self.root, '--by-batch', '--clear'],
                                capture_output=True, timeout=5)
        self.assertEqual(denied.returncode, 2)
        self.assertEqual(self.experience(), history)
        self.assertTrue(self.experience('--clear')['deleted'])
        self.assertEqual(self.experience('--by-batch')['by_batch'], [])
        self.assertFalse(self.experience()['batches'])
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['totals']['calls'], 6)
        self.assertEqual(ledger['totals']['unreported_calls'], 2)
        self.assertEqual(ledger['active'], 0)

    def test_interrupt_final_revision_check_excludes_experience(self):
        config = self.root/'.git/config'
        saved = config.read_bytes()

        def replies():
            yield dict(line=2, replacement='return (x + 1) % 24')
            # The last invalid edit has no replay. The next Git read is the final guard.
            config.unlink()
            os.mkfifo(config)
            yield {}

        with model_server(replies()) as port:
            command = self.cli + ['repair', 'hour', '--also', 'step', '--record-experience',
                                  '--repo', self.root, '--plan-stdin', '--attempts', '1',
                                  '--model', 'fixture', '--port', str(port)]
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True) as child:
                try:
                    child.stdin.write(json.dumps(self.plan))
                    child.stdin.close()
                    child.stdin = None
                    deadline = time.monotonic() + 8
                    while True:
                        self.assertLess(time.monotonic(), deadline)
                        if config.is_fifo():
                            try:
                                fd = os.open(config, os.O_WRONLY | os.O_NONBLOCK)
                            except OSError:
                                pass
                            else:
                                break
                        time.sleep(0.01)
                    with os.fdopen(fd, 'wb', buffering=0) as pipe:
                        pipe.write(saved)
                        config.unlink()
                        config.write_bytes(saved)
                        child.send_signal(signal.SIGINT)
                    out, _ = child.communicate(timeout=8)
                finally:
                    if child.poll() is None:
                        child.kill()
        self.assertTrue(child.returncode and not out)
        self.assertFalse(self.experience()['batches'])
        ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
        self.assertEqual(ledger['runs'][0]['state'], 'cancelled')
        self.assertEqual(ledger['active'], 0)
        self.assertEqual(ledger['totals']['calls'], 2)

    def test_cancel_during_delivery_or_history_lock_and_closed_stdout(self):
        edits = [dict(line=2, replacement='return (x + 1) % 24'), dict(line=2, replacement='return x + 2')]
        self.check_delivery(edits, ['--record-experience'], ['delivery', 'closed', 'lock'])

    def test_verified_pair_cancellation_during_delivery_and_parent_commit(self):
        self.check_delivery(self.cross_file_fixture(), ['--verify-pair', '--preflight-integration'],
                            ['delivery', 'lock'])

    def check_delivery(self, edits, options, phases):
        db = self.root.parent/'ledger'
        with model_server(edits * len(phases)) as port:
            command = self.cli + ['repair', 'hour', '--also', 'step', *options,
                                  '--repo', self.root, '--plan-stdin', '--model', 'fixture', '--port', str(port)]
            for index, phase in enumerate(phases, 1):
                with self.subTest(phase=phase):
                    reader, writer = os.pipe()
                    try:
                        if phase == 'closed':
                            os.close(reader)
                            reader = None
                        else:
                            os.set_blocking(writer, False)
                            size = 0
                            try:
                                while True:
                                    size += os.write(writer, b'x' * 4096)
                            except BlockingIOError:
                                os.set_blocking(writer, True)
                        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=writer,
                                              stderr=subprocess.PIPE, text=True) as child:
                            child.stdin.write(json.dumps(self.plan))
                            child.stdin.close()
                            child.stdin = None
                            if reader is not None:
                                deadline = time.monotonic() + 10
                                while True:
                                    self.assertLess(time.monotonic(), deadline)
                                    time.sleep(0.03)
                                    status = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
                                    if len(status['runs']) == index * 3 and status['active'] == 1:
                                        break
                                time.sleep(0.15)
                                lock = sqlite3.connect(db)
                                try:
                                    if phase == 'lock':
                                        lock.execute('BEGIN IMMEDIATE')
                                    else:
                                        child.send_signal(signal.SIGINT)
                                        self.assertNotEqual(child.wait(timeout=2), 0)
                                    while size:
                                        size -= len(os.read(reader, size))
                                    if phase == 'delivery':
                                        self.assertFalse(select.select([reader], [], [], 0)[0])
                                    if phase == 'lock':
                                        self.assertTrue(select.select([reader], [], [], 4)[0])
                                        self.assertTrue(os.read(reader, 4096))
                                        time.sleep(0.1)
                                        child.send_signal(signal.SIGINT)
                                        time.sleep(0.1)
                                finally:
                                    lock.close()
                            _, err = child.communicate(timeout=8)
                            if phase != 'closed':
                                self.assertIn('Discard any report output', err)
                    finally:
                        os.close(writer)
                        if reader is not None:
                            os.close(reader)
                    self.assertNotEqual(child.returncode, 0)
                    ledger = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))
                    self.assertEqual(ledger['runs'][-3]['state'], 'failed' if phase == 'closed' else 'cancelled')
                    self.assertEqual(ledger['active'], 0)
                    self.assertEqual(ledger['totals']['calls'], index * 2)
                    self.assertFalse(self.experience()['batches'])

    def test_retry_limits_preserve_a_fourth_attempt_success(self):
        edits = [{}, dict(line=2, replacement='return x + 3'), dict(line=2, replacement='return 0'),
                 dict(line=2, replacement='return (x + 1) % 24'), dict(line=2, replacement='return x + 2')]
        with model_server(edits) as port:
            out = self.invoke(self.plan, 'hour', port, ['--also', 'step', '--attempts', '4', '--record-experience'])
        self.assertEqual(out.returncode, 0, out.stderr)
        before = self.experience()
        self.assertNotIn('retry_limits', before)
        report = self.experience('--retry-limits')
        limits = report.pop('retry_limits')
        self.assertEqual(report, before)
        self.assertEqual([row['attempts'] for row in limits], [1, 2, 3, 4])
        self.assertEqual([row['reached'] for row in limits], [2, 1, 1, 1])
        self.assertEqual([row['verified_here'] for row in limits], [1, 0, 0, 1])
        self.assertEqual([row['lost_successes'] for row in limits], [1, 1, 1, 0])
        self.assertEqual([row['skipped_calls'] for row in limits], [3, 2, 1, 0])
        for row in limits:
            usage = row['skipped_usage']
            self.assertEqual(usage['input'] + usage['output'], 10 * row['skipped_calls'])
            self.assertEqual(usage['unpriced_calls'], row['skipped_calls'])
            self.assertEqual(row['skipped_reported_tokens'], 10 * row['skipped_calls'])
        denied = subprocess.run(self.cli + ['experience', '--repo', self.root, '--retry-limits', '--clear'],
                                capture_output=True, timeout=5)
        self.assertNotEqual(denied.returncode, 0)
        self.assertEqual(self.experience(), before)
        self.assertTrue(self.experience('--clear')['deleted'])
        self.assertEqual(self.experience('--retry-limits')['retry_limits'], [])
