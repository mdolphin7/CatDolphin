import http.client
import json
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

from app import CLI, HERE
from evals.fixture import STALL, model_server
from evals.retry import fixture, git


@unittest.skipUnless(os.name == 'posix' and CLI.is_file(), 'requires release CLI and sandbox')
class WatchedBatch(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir=CLI.parent)
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name).resolve()/'repo'
        self.repo.mkdir()
        self.plan = json.dumps(fixture(self.repo))

    def command(self, port, linger=0):
        return [sys.executable, '-EsB', HERE/'run_batch.py', '--repo', self.repo, '--model', 'fixture',
                '--port', str(port), '--attempts', '1', '--max-output-tokens', '512', '--timeout-secs', '10',
                '--delay', '0', '--linger', str(linger), 'billing_ticks', 'later_slot']

    def test_malformed_or_extra_arguments_cannot_start_inference(self):
        requests = []
        with model_server([], requests=requests) as port:
            cmd = self.command(port)
            for args, data in [(cmd, '{}'), (cmd, ' ' * 65537), (cmd[:-1], self.plan),
                               (cmd + ['--db', 'other'], self.plan), (cmd + ['--', '--help'], self.plan)]:
                result = subprocess.run(args, input=data, text=True, capture_output=True, timeout=10)
                self.assertTrue(result.returncode and not result.stdout)
        self.assertFalse(requests)

    def test_unavailable_model_never_reports_success(self):
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', 0))
            result = subprocess.run(self.command(sock.getsockname()[1]), input=self.plan,
                                    text=True, capture_output=True, timeout=35)
        self.assertNotEqual(result.returncode, 0)
        report = json.loads(result.stdout)
        self.assertEqual((report['failed'], report['usage']['unreported_calls']), (2, 2))

    def test_live_session_and_final_totals(self):
        first = dict(line=8, replacement='return (x + WINDOW - 1) // WINDOW')
        second = dict(line=8, replacement='return (x + 3) % COUNT')
        for actions, state in [([first, second], 'succeeded'), ([first, {}], 'failed'), ([STALL], 'cancelled')]:
            requests = []
            with self.subTest(state=state), model_server(actions, requests=requests) as port:
                with subprocess.Popen(self.command(port, 2), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE, text=True) as child:
                    try:
                        child.stdin.write(self.plan)
                        child.stdin.close()
                        child.stdin = None
                        url = child.stderr.readline().strip()
                        self.assertRegex(url, r'^http://127\.0\.0\.1:\d+$')
                        host = url.split('//')[1]

                        def get(path, headers):
                            conn = http.client.HTTPConnection(host, timeout=3)
                            try:
                                conn.request('GET', path, headers=headers)
                                response = conn.getresponse()
                                self.assertEqual(response.status, 200)
                                return response.read()
                            finally:
                                conn.close()

                        key = re.search(b'data-watch="([a-f0-9]+)"', get('/', {}))[1].decode()
                        deadline = time.monotonic() + 22
                        sent = False
                        while True:
                            self.assertLess(time.monotonic(), deadline)
                            raw = get('/frame', {'X-CatDolphin-Watch': key})
                            for marker in [b'billing_ticks', b'later_slot', b'fixture', b'.py', b'patch', b'goal']:
                                self.assertNotIn(marker, raw)
                            response = json.loads(raw)
                            if response['state'] == 'finished':
                                break
                            if state == 'cancelled' and requests and not sent:
                                child.send_signal(signal.SIGINT)
                                sent = True
                            time.sleep(0.05)
                        stdout, _ = child.communicate(timeout=6)
                    finally:
                        if child.poll() is None:
                            child.terminate()
                ledger = response['frame']['ledger']
                self.assertEqual(ledger['active'], 0)
                self.assertEqual(ledger['runs'][0]['state'], state)
                self.assertEqual(ledger['totals'], json.loads(stdout)['usage'])
                self.assertEqual(len(requests), len(actions))
                self.assertEqual(child.returncode, {'cancelled':130, 'succeeded':0, 'failed':1}[state])
                self.assertFalse(git(self.repo, 'status', '--porcelain'))
