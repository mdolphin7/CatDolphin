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
from evals.watch_trial import pair_plan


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
                               (cmd + ['final_fare', '--verify-pair'], self.plan),
                               (cmd + ['--db', 'other'], self.plan), (cmd + ['--', '--help'], self.plan)]:
                result = subprocess.run(args, input=data, text=True, capture_output=True, timeout=10)
                self.assertTrue(result.returncode and not result.stdout)
        self.assertFalse(requests)

    def trial(self, port):
        return [sys.executable, '-EsB', HERE/'run_batch.py', '--trial', '--model', 'fixture',
                '--port', str(port), '--delay', '0', '--linger', '0']

    def test_trial_rejects_external_selection_and_budget_overrides(self):
        for extra in [['--preflight-integration'], ['--repo', self.repo], ['--verify-pair'], ['billing_ticks', 'later_slot'],
                      ['--attempts', '1'], ['--timeout-secs', '5'], ['--max-output-tokens', '16']]:
            result = subprocess.run(self.trial(1) + extra, input=self.plan, text=True,
                                    capture_output=True, timeout=5)
            self.assertEqual(result.returncode, 2)
            self.assertNotIn('http://', result.stderr)

    def test_trial_uses_only_the_generated_plan_and_preserves_status(self):
        for known in [True, False]:
            requests = []
            with model_server(self.edits(), requests=requests, report_usage=known) as port:
                result = subprocess.run(self.trial(port), cwd=self.repo, input='not a plan',
                                        capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0 if known else 1, result.stderr)
            self.assertRegex(result.stderr, r'^http://127\.0\.0\.1:\d+\n')
            report = json.loads(result.stdout)
            self.assertEqual(report['integration'], 'passed' if known else 'skipped')
            self.assertEqual('combined_patch' in report, known)
            self.assertEqual(report['usage']['unreported_calls'], 0 if known else 2)
            self.assertEqual(len(requests), 2)
            for marker in ['not a plan', 'workflow', 'test_private', 'test_invisible', 'independent/']:
                self.assertNotIn(marker, json.dumps(requests) + result.stdout)
            self.assertFalse(git(self.repo, 'status', '--porcelain'))

    def test_trial_interrupt_stops_the_child_and_closes_the_viewer(self):
        requests = []
        with model_server([STALL], requests=requests) as port:
            with subprocess.Popen(self.trial(port), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True) as child:
                try:
                    deadline = time.monotonic() + 12
                    while not requests and child.poll() is None and time.monotonic() < deadline:
                        time.sleep(0.05)
                    self.assertTrue(requests)
                    child.send_signal(signal.SIGINT)
                    raw, err = child.communicate(timeout=12)
                finally:
                    if child.poll() is None:
                        child.terminate()
            self.assertEqual(child.returncode, 130)
            report = json.loads(raw)
            self.assertEqual((report['cancelled'], report['skipped']), (1, 1))
            self.assertEqual(report['usage']['unreported_calls'], 1)
            self.assertNotIn('combined_patch', report)
            address = err.splitlines()[0]
            with socket.socket() as probe:
                probe.settimeout(1)
                self.assertNotEqual(probe.connect_ex(('127.0.0.1', int(address.rsplit(':', 1)[1]))), 0)

    def test_unavailable_model_never_reports_success(self):
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', 0))
            result = subprocess.run(self.command(sock.getsockname()[1]), input=self.plan,
                                    text=True, capture_output=True, timeout=35)
        self.assertNotEqual(result.returncode, 0)
        report = json.loads(result.stdout)
        self.assertEqual((report['failed'], report['usage']['unreported_calls']), (2, 2))

    def pair_plan(self, expected, extra=''):
        return json.dumps(pair_plan(self.repo, json.loads(self.plan), expected, extra))

    def test_pair_needs_both_the_flag_and_matching_plan(self):
        requests = []
        with model_server([], requests=requests) as port:
            cmd = self.command(port)
            pair = self.pair_plan(2)
            unpaired = json.loads(pair)
            del unpaired['integration']
            for args, data in [(cmd + ['--verify-pair'], json.dumps(unpaired)), (cmd, pair),
                               (cmd[:-1] + ['final_fare', '--verify-pair'], pair)]:
                result = subprocess.run(args, input=data, text=True, capture_output=True, timeout=10)
                self.assertTrue(result.returncode and not result.stdout)
        self.assertFalse(requests)

    def test_preflight_requires_explicit_pair_before_starting_viewer(self):
        result = subprocess.run(self.command(1) + ['--preflight-integration'], input=self.pair_plan(2),
                                text=True, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 2)
        self.assertNotIn('http://', result.stderr)

    def test_pair_timeout_retains_usage_but_no_combined_patch(self):
        plan = self.pair_plan(2, 'if combined() == 2:\n    import time\n    time.sleep(7)\n')
        with model_server(self.edits()) as port:
            cmd = self.command(port) + ['--verify-pair']
            cmd[cmd.index('--timeout-secs') + 1] = '3'
            result = subprocess.run(cmd, input=plan, text=True, capture_output=True, timeout=20)
        self.assertEqual(result.returncode, 1)
        report = json.loads(result.stdout)
        self.assertEqual((report['succeeded'], report['integration']), (2, 'timeout'))
        self.assertEqual(report['usage']['calls'], 2)
        self.assertNotIn('combined_patch', report)

    @staticmethod
    def edits():
        return [dict(line=8, replacement='return (x + WINDOW - 1) // WINDOW'),
                dict(line=8, replacement='return (x + 3) % COUNT')]

    def test_live_session_and_final_totals(self):
        first, second = self.edits()
        for actions, state, pair in [([first, second], 'succeeded', None), ([first, {}], 'failed', None),
                                     ([STALL], 'cancelled', None), ([first, second], 'succeeded', 'passed'),
                                     ([first, second], 'failed', 'failed'), ([STALL], 'cancelled', 'skipped'),
                                     ([], 'failed', 'unavailable')]:
            plan = self.plan if pair is None else self.pair_plan(3 if pair == 'failed' else 2, f'# {pair}')
            requests = []
            with self.subTest(state=state, pair=pair), model_server(actions, requests=requests) as port:
                command = self.command(port, 2) + (['--verify-pair'] if pair is not None else [])
                if pair in ('passed', 'skipped', 'unavailable'):
                    command.append('--preflight-integration')
                if pair == 'unavailable':
                    data = json.loads(plan)
                    data['integration']['private_modules'] = ['missing_private.py']
                    plan = json.dumps(data)
                with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE, text=True) as child:
                    try:
                        child.stdin.write(plan)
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

                        page = get('/', {})
                        self.assertIn(b'data-planned="2"', page)
                        self.assertNotIn(b'billing_ticks', page)
                        key = re.search(b'data-watch="([a-f0-9]+)"', page)[1].decode()
                        deadline = time.monotonic() + 22
                        sent = False
                        while True:
                            self.assertLess(time.monotonic(), deadline)
                            raw = get('/frame', {'X-CatDolphin-Watch': key})
                            for marker in [b'billing_ticks', b'later_slot', b'fixture', b'.py', b'patch', b'goal',
                                           b'workflow', b'combined', b'private', b'return ']:
                                self.assertNotIn(marker, raw)
                            response = json.loads(raw)
                            if response['state'] == 'finished':
                                break
                            if state == 'cancelled' and requests and not sent:
                                child.send_signal(signal.SIGINT)
                                sent = True
                            time.sleep(0.05)
                        stdout, stderr = child.communicate(timeout=6)
                    finally:
                        if child.poll() is None:
                            child.terminate()
                ledger = response['frame']['ledger']
                self.assertEqual(ledger['active'], 0)
                self.assertEqual(ledger['runs'][0]['state'], state)
                if pair == 'unavailable':
                    self.assertEqual(child.returncode, 1)
                    self.assertFalse(stdout or requests or any(ledger['totals'].values()))
                    self.assertEqual(len(ledger['runs']), 1)
                    self.assertIn('integration inputs unavailable', stderr)
                    self.assertNotIn('missing_private', stderr)
                    continue
                report = json.loads(stdout)
                self.assertEqual(ledger['totals'], report['usage'])
                if pair is not None:
                    self.assertEqual(report['integration'], pair)
                    self.assertEqual('combined_patch' in report, pair == 'passed')
                    if state != 'cancelled':
                        self.assertEqual([r['state'] for r in ledger['runs'][1:]], ['succeeded'] * 2)
                    self.assertNotIn('workflow', json.dumps(requests))
                self.assertEqual(len(requests), len(actions))
                self.assertEqual(child.returncode, {'cancelled':130, 'succeeded':0, 'failed':1}[state])
                self.assertFalse(git(self.repo, 'status', '--porcelain'))
