"""Read-only terminal sessions against synthetic committed files and loopback responses."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import tempfile
import time
import unittest

from evals.fixture import model_server, STALL
from evals.project import git


def response(value):
    return [dict(action='read', start=1), dict(action='answer', text=value, lines=[2])]


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
class ChatTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        tmp = Path(folder.name).resolve()
        self.repo = tmp/'repo'
        self.repo.mkdir()
        git(self.repo, 'init', '-q', '--template=')
        self.source = self.repo/'pages.py'
        self.source.write_text('def page_limit():\n    return 37\n')
        (self.repo/'zones.py').write_text('def zone_size():\n    return 12\n')
        self.base = self.commit()
        self.source.write_text('dirty checkout')
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--db', tmp/'ledger']

    def commit(self):
        git(self.repo, 'add', '.')
        git(self.repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'test')
        return git(self.repo, 'rev-parse', 'HEAD')

    def command(self, port):
        return self.cli + ['chat', '--repo', self.repo, '--model', 'fixture', '--port', str(port)]

    def status(self):
        return json.loads(subprocess.check_output(self.cli + ['--json', 'status'], timeout=5))

    def test_independent_questions_and_usage(self):
        requests = []
        with model_server(response('37') + response('12'), requests=requests) as port:
            data = 'unique-marker page_limit?\r\nWhat is the zone size?\n/quit\npage_limit?\n'
            result = subprocess.check_output(self.command(port) + ['--json'], input=data, text=True, timeout=10)
        first, second = map(json.loads, result.splitlines())
        self.assertEqual(len(requests), 4)
        self.assertNotIn('unique-marker', json.dumps(requests[2:]))
        self.assertNotIn('dirty checkout', json.dumps(requests))
        status = self.status()
        self.assertEqual(status['active'], 0)
        self.assertEqual(len(status['runs']), 2)
        for r, run, expected in zip([first, second], status['runs'], ['37', '12']):
            self.assertEqual((r['base'], r['run_id'], r['text']), (self.base, run['id'], expected))
            self.assertEqual(r['usage'], run['usage'])
            self.assertEqual(r['usage']['calls'], 2)
            self.assertEqual([t['line'] for t in r['retrieved'] if t['cited']], [2])
        self.assertEqual(self.source.read_text(), 'dirty checkout')
        self.assertNotIn(b'unique-marker', self.cli[-1].read_bytes())

    def test_follow_reuses_only_the_last_successful_term(self):
        requests = []
        actions = response('prior-answer') + response('37') + response('12') * 2
        with model_server(actions, requests=requests) as port:
            data = 'What is the page limit? first-marker\n/follow Who calls it?\nzone_size?\n/follow 这个值是多少？\n'
            result = subprocess.check_output(self.command(port) + ['--json'], input=data, text=True, timeout=15)
        rows = list(map(json.loads, result.splitlines()))
        self.assertEqual(len(requests), 8)
        self.assertEqual([r['usage']['calls'] for r in rows], [2]*4)
        self.assertEqual([r['retrieved'][0]['path'] for r in rows], ['pages.py']*2 + ['zones.py']*2)
        self.assertIn('page_limit Who calls it?', json.dumps(requests[2]))
        for marker in ('first-marker', 'prior-answer', '/follow'):
            self.assertNotIn(marker, json.dumps(requests[2:]))
        self.assertNotIn('page_limit', json.dumps(requests[4:]))

    def test_clear_and_invalid_commands_do_not_send_a_question(self):
        for command in ['/clear\n/follow why?', '/follow', '/unknown page_limit', '/follow ' + 'x'*4088]:
            requests = []
            with model_server(response('37'), requests=requests) as port:
                result = subprocess.run(self.command(port) + ['--json'], input='page_limit?\n'+command,
                                        text=True, capture_output=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(len(requests), 2)
            self.assertEqual(json.loads(result.stdout)['text'], '37')

    def test_display_and_missing_usage(self):
        with model_server(response('37\x1b[2J\rtest'), report_usage=False) as port:
            result = subprocess.check_output(self.command(port), input='page_limit?\n', text=True, timeout=10)
        self.assertNotIn('\x1b', result)
        self.assertIn('pages.py:2', result)
        self.assertIn('2 missing usage reports', result)

    def test_invalid_input_or_empty_session_never_contacts_model(self):
        requests = []
        with model_server([], requests=requests) as port:
            self.assertEqual(subprocess.check_output(self.command(port), input=b'\n'*32 + b'page_limit?\n',
                                                     timeout=5), b'')
            for question in [b'', b'\n/quit\n', b'x'*4097, b'\xff', b'page_limit\x00', b'no_match',
                             b'page_limit zone_size', b'\x60page_limit\x60 \x60zone_size\x60']:
                result = subprocess.run(self.command(port), input=question, capture_output=True, timeout=5)
                self.assertEqual(result.returncode == 0, question in [b'', b'\n/quit\n'])
                self.assertFalse(result.stdout)
        self.assertFalse(requests)
        self.assertFalse(self.status()['runs'])

    @unittest.skipUnless(os.name == 'posix', 'requires POSIX pipe polling and SIGINT')
    def test_changed_head_and_interrupt(self):
        for mode in ['changed', 'idle', 'request']:
            requests = []
            with self.subTest(mode=mode), model_server(response('37') + [STALL], requests=requests) as port:
                with subprocess.Popen(self.command(port) + ['--json'], stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as child:
                    try:
                        child.stdin.write('page_limit?\n')
                        child.stdin.flush()
                        self.assertTrue(select.select([child.stdout], [], [], 8)[0])
                        self.assertEqual(json.loads(child.stdout.readline())['text'], '37')
                        if mode == 'changed':
                            (self.repo/'marker').write_text('new')
                            self.source.write_text('def page_limit():\n    return 37\n')
                            self.commit()
                        if mode == 'request':
                            child.stdin.write('zone_size?\n')
                            child.stdin.flush()
                            deadline = time.monotonic() + 4
                            while len(requests) < 3 and time.monotonic() < deadline:
                                time.sleep(.01)
                            self.assertEqual(len(requests), 3)
                        if mode != 'changed':
                            time.sleep(.1)
                            child.send_signal(signal.SIGINT)
                            child.wait(timeout=4)
                        stdout, _ = child.communicate('zone_size?\n' if mode == 'changed' else None, timeout=5)
                        self.assertTrue(child.returncode and not stdout)
                        self.assertEqual(len(requests), 3 if mode == 'request' else 2)
                        self.assertFalse(self.status()['active'])
                    finally:
                        if child.poll() is None:
                            child.kill()
