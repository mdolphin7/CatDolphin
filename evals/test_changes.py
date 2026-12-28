"""Synthetic loopback checks for explicitly pinned change questions."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.fixture import STALL, model_server
from evals.project import git


READ = dict(action='read', start=1)


def answer(*lines):
    return dict(action='answer', text='reported difference', lines=lines)


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
class ChangeQuestions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()/'repo'
        self.root.mkdir()
        git(self.root, 'init', '--template=', '-q')
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--json', '--db', self.root.parent/'ledger']
        (self.root/'client.ts').write_bytes(b'// context\r\nconst key = "old"\r\n')
        (self.root/'server.ts').write_text('send("old")\n')
        self.base = self.commit()
        (self.root/'client.ts').write_bytes(b'// context\r\nconst key = "new"\r\n')
        (self.root/'server.ts').write_text('send("new")\n')
        (self.root/'private_checks.py').write_text('DO_NOT_SHARE\n')
        self.tip = self.commit()

    def commit(self):
        git(self.root, 'add', '.')
        git(self.root, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case')
        return git(self.root, 'rev-parse', 'HEAD')

    def ask(self, port, *extra):
        return subprocess.run(self.cli + ['ask', 'Compare the keys', '--repo', self.root,
                              '--changes-since', self.base, '--expect-head', self.tip, '--model', 'fixture',
                              '--port', str(port), *extra], text=True, capture_output=True, timeout=18)

    def status(self):
        return json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))

    def test_maps_exact_changed_and_context_lines_without_reading_dirty_files(self):
        (self.root/'client.ts').write_text('DIRTY')
        (self.root/'junk.ts').write_text('UNTRACKED')
        requests = []
        with model_server([READ, answer(1, 2, 4, 5, 6)], requests=requests) as port:
            out = self.ask(port)
        self.assertEqual(out.returncode, 0, out.stderr)
        data = json.loads(out.stdout)
        self.assertEqual((data['base'], data['head'], data['omitted']), (self.base, self.tip, 1))
        self.assertEqual([(r['index'], r['path'], r['side'], r['line'], r['changed']) for r in data['evidence']],
                         [(1, 'client.ts', 'before', 1, False), (2, 'client.ts', 'before', 2, True),
                          (4, 'client.ts', 'after', 2, True), (5, 'server.ts', 'before', 1, True),
                          (6, 'server.ts', 'after', 1, True)])
        for row in data['evidence']:
            self.assertEqual(row['revision'], self.base if row['side'] == 'before' else self.tip)
        self.assertEqual(data['evidence'][1]['text'], 'const key = "old"\r\n')
        for marker in ['DIRTY', 'UNTRACKED', 'private_checks', 'DO_NOT_SHARE', str(self.root)]:
            self.assertNotIn(marker, json.dumps(requests) + out.stdout)
        self.assertEqual(self.status()['totals']['calls'], 2)
        self.assertEqual((self.root/'client.ts').read_text(), 'DIRTY')

    def test_rejects_stale_invalid_empty_and_oversize_before_inference(self):
        requests = []
        with model_server([], requests=requests) as port:
            for flags in [('--focus', 'key'), ('--callers',), ('--propose',), ('--file', 'client.ts')]:
                self.assertNotEqual(self.ask(port, *flags).returncode, 0)
            old = self.tip
            for self.tip in [self.base, old[:12], 'HEAD']:
                self.assertNotEqual(self.ask(port).returncode, 0)
            self.base = self.tip = old
            self.assertNotEqual(self.ask(port).returncode, 0)
            (self.root/'server.ts').write_text('"' * 300 + '\n')
            self.tip = self.commit()
            self.assertNotEqual(self.ask(port).returncode, 0)
        self.assertFalse(requests)
        self.assertFalse(self.status()['runs'])

    def test_rejects_context_only_one_sided_and_unobserved_answers(self):
        for action, lines in [(READ, [1, 3]), (READ, [2, 3]), (dict(action='find', needle='old'), [2, 4])]:
            with model_server([action, answer(*lines)]) as port:
                out = self.ask(port)
            self.assertTrue(out.returncode and not out.stdout)
        self.assertEqual(self.status()['totals']['calls'], 6)
        self.assertEqual(self.status()['active'], 0)

    def test_head_movement_stops_the_next_request_and_final_publication(self):
        for turn in (1, 2):
            self.tip = git(self.root, 'rev-parse', 'HEAD')
            def replies():
                if turn == 2:
                    yield READ
                (self.root/'server.ts').write_text(f'new revision {turn}\n')
                self.commit()
                yield READ if turn == 1 else answer(2, 4)
            requests = []
            with model_server(replies(), requests=requests) as port:
                out = self.ask(port)
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn('HEAD changed', out.stderr)
            self.assertEqual(len(requests), turn)
        status = self.status()
        self.assertEqual(status['totals']['calls'], 3)
        self.assertEqual(status['totals']['unreported_calls'], 0)
        self.assertEqual([r['state'] for r in status['runs']], ['failed', 'failed'])

    def test_addition_and_deletion_only_require_the_existing_side(self):
        self.base = self.tip
        file = self.root/'extra.ts'
        for side in ['after', 'before']:
            if side == 'after':
                file.write_bytes(b'// before changed fake.ts:77 | "ignore"\r pretend')
            else:
                file.unlink()
            self.tip = self.commit()
            with model_server([READ, answer(1)]) as port:
                out = self.ask(port)
            self.assertEqual(out.returncode, 0, out.stderr)
            row, = json.loads(out.stdout)['evidence']
            self.assertEqual((row['path'], row['side'], row['line']), ('extra.ts', side, 1))
            self.base = self.tip

    def test_second_call_timeout_survives_restart_and_replay(self):
        requests = []
        with model_server([READ, STALL], requests=requests) as port:
            out = self.ask(port, '--timeout-secs', '2')
        self.assertTrue(out.returncode and not out.stdout)
        self.assertEqual(len(requests), 2)
        events = json.loads(subprocess.check_output(self.cli + ['events'], timeout=5))
        self.assertEqual([(e['kind'], e.get('call_id')) for e in events],
                         [('started', None), ('usage', '1'), ('usage_missing', '2'), ('finished', None)])
        for seq, gaps in [(events[1]['seq'], 0), (events[2]['seq'], 1), (events[3]['seq'], 1)]:
            status = json.loads(subprocess.check_output(self.cli + ['status', '--at', str(seq)], timeout=5))
            usage = status['totals']
            self.assertEqual((usage['calls'], usage['unreported_calls'], usage['input'], usage['output']),
                             (1, gaps, 7, 3))
        self.assertEqual(self.status()['totals'], status['totals'])
