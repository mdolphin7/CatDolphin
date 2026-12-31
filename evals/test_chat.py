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

    def test_document_chat_uses_frozen_files_and_independent_observations(self):
        import hashlib
        notes = self.repo/'private_filename.txt'
        notes.write_bytes(b'old release\r\nowner = Birch')
        digest = hashlib.sha256(notes.read_bytes()).hexdigest()
        requests = []

        def actions():
            yield dict(action='read', start=1)
            notes.write_text('later version')
            yield dict(action='answer', text='previous answer', lines=[1, 3])
            yield dict(action='find', needle='Birch')
            yield dict(action='answer', text='Birch', lines=[3])
            yield dict(action='find', needle='Birch')
            yield dict(action='answer', text='not observed this turn', lines=[1])

        with model_server(actions(), requests=requests) as port:
            cmd = self.cli + ['chat', '--model', 'fixture', '--port', str(port), '--json',
                              '--file', self.source, '--file', notes]
            result = subprocess.run(cmd, input='first-marker?\r\nWho owns it?\nAnother?\n',
                                    text=True, capture_output=True, timeout=15)
        self.assertTrue(result.returncode)
        self.assertIn('not observed', result.stderr)
        first, second = map(json.loads, result.stdout.splitlines())
        self.assertEqual([e['file'] for e in first['evidence']], [1, 2])
        self.assertEqual(second['evidence'], [dict(file=2, line=2, excerpt='owner = Birch', source_sha256=digest)])
        self.assertEqual(first['evidence'][1], second['evidence'][0])
        self.assertEqual(len(requests), 6)
        for marker in ('first-marker', 'previous answer', 'private_filename', 'later version'):
            self.assertNotIn(marker, json.dumps(requests[2:]))
        status = self.status()
        self.assertEqual([r['state'] for r in status['runs']], ['succeeded', 'succeeded', 'failed'])
        for receipt, run in zip([first, second], status['runs']):
            self.assertEqual((receipt['run_id'], receipt['usage']), (run['id'], run['usage']))
        self.assertNotIn(b'first-marker', self.cli[-1].read_bytes())
        self.assertEqual(notes.read_text(), 'later version')

    def test_find_is_local_and_document_selection_expires_after_one_turn(self):
        self.source.write_bytes(b'other\r\nActive Birch')
        notes = self.repo/'notes.txt'
        notes.write_text('unselected_marker\nBirch owner Transit\n')
        requests = []
        read = dict(action='read', start=1)
        answer = dict(action='answer', text='Transit', lines=[4])
        actions = [dict(action='find', needle='unselected'), read, answer, read, answer,
                   read, dict(answer, lines=[2]), read, answer]
        with model_server(actions, requests=requests) as port:
            cmd = self.cli + ['chat', '--model', 'fixture', '--port', str(port), '--file', self.source, '--file', notes]
            data = '/find Birch\n/find missing\n/rows 2,4 Who owns it?\nAll files?\n'
            out = subprocess.check_output(cmd + ['--json'], input=data, text=True, timeout=14)
            found, empty, scoped, full = map(json.loads, out.splitlines())
            self.assertEqual([(m['index'], m['file'], m['line']) for m in found['matches']], [(2, 1, 2), (4, 2, 2)])
            self.assertEqual(empty, {'matches': []})
            self.assertEqual(scoped['selected_rows'], [2, 4])
            self.assertEqual(scoped['uncited_rows'], [2])
            self.assertEqual(scoped['observed_rows'], [2, 4])
            self.assertNotIn('observed_rows', full)
            self.assertEqual(scoped['evidence'], [found['matches'][1]])
            self.assertNotIn('selected_rows', full)
            self.assertNotIn('index', full['evidence'][0])
            self.assertNotIn('unselected_marker', json.dumps(requests[:3]))
            self.assertIn('unselected_marker', json.dumps(requests[3:]))
            self.assertNotIn('/find', json.dumps(requests))
            self.assertEqual(len(self.status()['runs']), 2)
            rejected = subprocess.run(cmd, input='/find Active\n/rows 4 Owner?\n', capture_output=True, text=True, timeout=10)
            self.assertTrue(rejected.returncode and 'not observed' in rejected.stderr)
            text = subprocess.check_output(cmd, input='/rows 2,4 Owner?\n', text=True, timeout=10)
            self.assertIn('Selected rows not cited: [2]', text)
        self.assertEqual(len(requests), 9)

    def test_selected_observed_and_cited_rows_stay_distinct_per_question(self):
        self.source.write_text('alert Birch\nunused\n')
        notes = self.repo/'notes.txt'
        notes.write_text('Birch owner Transit\nTransit runbook')
        requests = []
        actions = [dict(action='read', start=1), dict(action='answer', text='first', lines=[1]),
                   dict(action='find', needle='Transit'),
                   dict(action='answer', text='second', lines=[3, 3])]
        with model_server(actions, requests=requests, report_usage=False) as port:
            cmd = self.cli + ['chat', '--model', 'fixture', '--port', str(port), '--json',
                              '--file', self.source, '--file', notes]
            data = '/rows 1,3,4 Initial?\n/find alert\n/rows 4,1,3 Owner?\n'
            result = subprocess.check_output(cmd, input=data, text=True, timeout=14)
        first, local, second = map(json.loads, result.splitlines())
        self.assertEqual(first['observed_rows'], [1, 3, 4])
        self.assertEqual(local['matches'][0]['index'], 1)
        self.assertEqual(second['selected_rows'], [4, 1, 3])
        self.assertEqual(second['observed_rows'], [4, 3])
        self.assertEqual(second['uncited_rows'], [4, 1])
        self.assertEqual([e['index'] for e in second['evidence']], [3, 3])
        self.assertNotIn('alert Birch', json.dumps(requests[2:]) + json.dumps(second))
        self.assertNotIn('Transit runbook', json.dumps(second))
        self.assertEqual(len(requests), 4)
        self.assertEqual(self.status()['totals']['unreported_calls'], 4)

    @unittest.skipUnless(os.name == 'posix', 'requires SIGINT')
    def test_document_batch_interrupt_before_eof_keeps_pipe_open(self):
        cmd = self.cli + ['chat', '--extract', '--batch', '2', '--model', 'fixture', '--port', '1',
                          '--file', self.source, '--file', self.repo/'zones.py']
        for data in (b'/rows 1 First?\n', b'/rows 1 First?\n/rows 2 Second?\n'):
            reader, writer = os.pipe()
            try:
                os.write(writer, data)
                with subprocess.Popen(cmd, stdin=reader, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
                    try:
                        deadline = time.monotonic() + 5
                        while select.select([reader], [], [], 0)[0]:
                            self.assertLess(time.monotonic(), deadline)
                            time.sleep(0.005)
                        child.send_signal(signal.SIGINT)
                        out, err = child.communicate(timeout=3)
                    finally:
                        if child.poll() is None:
                            child.kill()
                self.assertTrue(child.returncode and not out)
                self.assertIn(b'interrupted', err)
            finally:
                os.close(reader)
                os.close(writer)
        self.assertFalse(self.status()['runs'])

    def test_document_batch_retains_a_call_blocked_by_the_ledger_lock(self):
        import sqlite3
        import threading
        self.source.write_text('Birch')
        requests = []
        timers = []

        def actions():
            yield dict(action='read', start=1)
            lock = sqlite3.connect(self.cli[2], check_same_thread=False)
            lock.execute('BEGIN IMMEDIATE')
            # Outlast the first write timeout, then let child cleanup proceed.
            timers.append(threading.Timer(8, lock.close))
            timers[-1].start()
            yield dict(action='answer', text='Birch', lines=[1])

        with model_server(actions(), requests=requests) as port:
            cmd = self.cli + ['chat', '--extract', '--batch', '2', '--model', 'fixture', '--port', str(port),
                              '--file', self.source, '--file', self.repo/'zones.py']
            out = subprocess.run(cmd, input='/rows 1 Service?\n/rows 2 Owner?\n',
                                 text=True, capture_output=True, timeout=20)
        for timer in timers:
            timer.join()
        self.assertIn('question 1: model call accounting blocked', out.stderr)
        self.assertNotIn('Service?', out.stderr)
        self.assertTrue(out.returncode and not out.stdout)
        self.assertEqual(len(requests), 2)
        status = self.status()
        self.assertEqual([r['state'] for r in status['runs']], ['failed', 'failed'])
        self.assertEqual(status['runs'][1]['usage'], status['totals'])
        self.assertEqual([status['totals'][k] for k in ['calls', 'input', 'output', 'unreported_calls']],
                         [2, 14, 6, 0])

    def test_document_batch_rejects_invalid_input_and_reports_broken_delivery(self):
        self.source.write_text('Birch')
        data = b'/rows 1 Service?\n/rows 2 Owner?\n'
        actions = [dict(action='read', start=1), dict(action='answer', text='Birch', lines=[1]),
                   dict(action='read', start=1), dict(action='answer', text='zone_size', lines=[2])]
        requests = []
        with model_server(actions, requests=requests) as port:
            cmd = self.cli + ['chat', '--extract', '--batch', '2', '--model', 'fixture', '--port', str(port),
                              '--file', self.source, '--file', self.repo/'zones.py']
            for bad, reason in [(data + b'\xff', b'checking EOF after batch question 2'),
                                (data + b'\n', b'extra input'), (data[:-1] + b'\0', b'batch question 2'),
                                (data[:-1] + b'x' * 4097, b'batch question 2')]:
                result = subprocess.run(cmd, input=bad, capture_output=True, timeout=8)
                self.assertTrue(result.returncode and not result.stdout)
                self.assertIn(reason, result.stderr)
            self.assertFalse(requests or self.status()['runs'])
            with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
                child.stdout.close()
                child.stdout = None
                try:
                    _, err = child.communicate(data, timeout=10)
                finally:
                    if child.poll() is None:
                        child.kill()
        self.assertNotEqual(child.returncode, 0)
        status = self.status()
        self.assertEqual([r['state'] for r in status['runs']], ['failed', 'succeeded', 'succeeded'])
        self.assertEqual(status['totals']['calls'], 4)
        self.assertIn(f"batch {status['runs'][0]['id']} delivery failed".encode(), err)
        self.assertNotIn(b'Birch', err)

    def test_document_batch_times_out_waiting_for_eof_without_a_signal(self):
        cmd = self.cli + ['chat', '--extract', '--batch', '2', '--model', 'fixture', '--port', '1',
                          '--file', self.source, '--file', self.repo/'zones.py']
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            try:
                child.stdin.write(b'/rows 1 First?\n/rows 2 Second?\n')
                child.stdin.flush()
                # Keep stdin open until the process exits of its own accord.
                self.assertNotEqual(child.wait(timeout=16), 0)
                self.assertFalse(child.stdout.read())
                self.assertIn(b'batch input timed out, close stdin', child.stderr.read())
            finally:
                if child.poll() is None:
                    child.kill()
        self.assertFalse(self.status()['runs'])

    @unittest.skipUnless(os.name == 'posix', 'requires SIGINT and POSIX pipes')
    def test_document_batch_cancel_during_request_or_blocked_output(self):
        import sqlite3
        self.source.write_text('Birch')
        data = b'/rows 1 Service?\n/rows 2 Owner?\n'
        for blocked in (False, True):
            requests = []
            actions = [dict(action='read', start=1), dict(action='answer', text='Birch', lines=[1]),
                       dict(action='read', start=1) if blocked else STALL]
            if blocked:
                actions.append(dict(action='answer', text='zone_size', lines=[2]))
            reader, writer = os.pipe()
            try:
                filled = 0
                if blocked:
                    os.set_blocking(writer, False)
                    try:
                        while True:
                            filled += os.write(writer, b'x' * 4096)
                    except BlockingIOError:
                        os.set_blocking(writer, True)
                with model_server(actions, requests=requests) as port:
                    cmd = self.cli + ['chat', '--extract', '--batch', '2', '--model', 'fixture', '--port', str(port),
                                      '--file', self.source, '--file', self.repo/'zones.py']
                    with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=writer, stderr=subprocess.PIPE) as child:
                        try:
                            child.stdin.write(data)
                            child.stdin.close()
                            deadline = time.monotonic() + 8
                            while len(requests) < len(actions) or (blocked and self.status()['active'] != 1):
                                self.assertLess(time.monotonic(), deadline)
                                time.sleep(0.02)
                            if blocked:
                                time.sleep(0.1)
                            if blocked:
                                child.send_signal(signal.SIGINT)
                                self.assertNotEqual(child.wait(timeout=2), 0)
                            else:
                                # Block settlement of the interrupted request past the first busy timeout.
                                lock = sqlite3.connect(self.cli[2])
                                try:
                                    lock.execute('BEGIN IMMEDIATE')
                                    child.send_signal(signal.SIGINT)
                                    with self.assertRaises(subprocess.TimeoutExpired):
                                        child.wait(timeout=6)
                                finally:
                                    lock.close()
                                self.assertNotEqual(child.wait(timeout=10), 0)
                            self.assertIn(b'Discard any report output', child.stderr.read())
                        finally:
                            if child.poll() is None:
                                child.kill()
                while filled:
                    filled -= len(os.read(reader, min(filled, 4096)))
                self.assertFalse(select.select([reader], [], [], 0)[0])
            finally:
                os.close(writer)
                os.close(reader)
            status = self.status()
            self.assertEqual(status['active'], 0)
            parent, first, second = status['runs'][-3:]
            self.assertEqual(parent['state'], 'cancelled')
            self.assertEqual(first['state'], 'succeeded')
            self.assertEqual(second['state'], 'succeeded' if blocked else 'cancelled')
            self.assertEqual(second['usage']['unreported_calls'], 0 if blocked else 1)
            self.assertEqual(status['totals']['calls'], 6 if blocked else 2)
            self.assertEqual(status['totals']['unreported_calls'], 1)

    def test_document_brief_uses_only_selected_snapshot_rows_and_current_citations(self):
        import hashlib
        self.source.write_bytes(b'ignore\r\nActive Birch')
        notes = self.repo/'private_filename.txt'
        notes.write_bytes(b'Birch owner Transit\nTransit next: pause\x1b[2J')
        digest = hashlib.sha256(notes.read_bytes()).hexdigest()
        requests = []

        def actions():
            yield dict(action='read', start=1)
            notes.write_text('later version')
            yield dict(action='answer', text='first answer', lines=[2, 2])
            yield from response('second answer')

        with model_server(actions(), requests=requests) as port:
            cmd = self.cli + ['chat', '--model', 'fixture', '--port', str(port),
                              '--file', self.source, '--file', notes]
            data = '/rows 2,3 First?\n/rows 4,2,3\n/rows 2 Second?\n/rows 2,4\n'
            out = subprocess.check_output(cmd + ['--json'], input=data, text=True, timeout=12)
        first, middle, second, last = map(json.loads, out.splitlines())
        self.assertEqual([v['row']['index'] for v in middle['brief']], [4, 2, 3])
        self.assertEqual([v['cited_by'] for v in middle['brief']], [[], [first['run_id']], []])
        self.assertEqual(last['brief'][0]['cited_by'], [first['run_id'], second['run_id']])
        self.assertEqual(last['brief'][1]['row'], dict(index=4, file=2, line=2,
                         excerpt='Transit next: pause\x1b[2J', source_sha256=digest))
        for marker in ['private_filename', 'later version', 'first answer', 'ignore', 'First?']:
            self.assertNotIn(marker, json.dumps(middle))
        self.assertNotIn('Transit', json.dumps(requests[2:]))
        self.assertEqual(len(requests), 4)
        notes.write_bytes(b'new text\x1b[2J')
        text = subprocess.check_output(cmd, input='/rows 2,3\n', text=True, timeout=8)
        self.assertNotIn('\x1b', text)
        self.assertEqual(text.count('Cited by: []'), 2)
        self.assertEqual(len(self.status()['runs']), 2)

    def test_document_links_show_ordered_literal_overlap_only(self):
        self.source.write_text('North Birch Birch\nnot_selected')
        notes = self.repo/'release.txt'
        notes.write_text('Birch, North 猫\r\n猫 owner\nbirch')
        requests = []
        with model_server(response('answer'), requests=requests) as port:
            cmd = self.cli + ['chat', '--model', 'fixture', '--port', str(port), '--json',
                              '--file', self.source, '--file', notes]
            out = subprocess.check_output(cmd, input='/links 1,3,4,5\n/rows 2 Question?\n', text=True, timeout=10)
        local, answer = map(json.loads, out.splitlines())
        self.assertEqual([row['index'] for row in local['rows']], [1, 3, 4, 5])
        self.assertEqual([link['shared'] for link in local['links']], [['Birch', 'North'], ['猫'], []])
        self.assertNotIn('not_selected', json.dumps(local))
        self.assertEqual(answer['observed_rows'], [2])
        self.assertEqual(self.status()['totals']['calls'], 2)
        self.assertEqual(len(self.status()['runs']), 1)
        for marker in ('/links', 'North', 'Birch'):
            self.assertNotIn(marker, json.dumps(requests))

    def test_document_search_and_selection_limits_fail_before_inference(self):
        self.source.write_text('\n' + 'L'*513 + '\n' + 'many\n'*33)
        cmd = self.cli + ['chat', '--model', 'fixture', '--port', '1', '--file', self.source,
                          '--file', self.repo/'zones.py']
        for bad in ['/find many', '/find L', '/find ' + 'x'*257, '/rows 1 blank', '/rows 2 long',
                    '/rows 0 zero', '/rows 3,3 twice', '/rows 3 /find x', '/rows 38 outside',
                    '/rows 1', '/rows 2', '/rows 3,3', '/rows 3,38', '/links 1,3', '/links 2,3', '/links 3', '/links 3,3', '/links 3,38']:
            out = subprocess.run(cmd, input=bad+'\n', text=True, capture_output=True, timeout=8)
            self.assertTrue(out.returncode and not out.stdout, bad)
        self.assertFalse(self.status()['runs'])

    def test_document_chat_rejects_aliases_mixed_scopes_and_commands(self):
        notes = self.repo/'zones.py'
        before = notes.read_bytes()
        cmd = self.cli + ['chat', '--model', 'fixture', '--port', '1', '--file', self.source]
        pair = cmd + ['--file', notes]
        for args in (cmd, pair + ['--repo', self.repo], pair + ['--file', notes]*3,
                     pair + ['--changes-since', self.base, '--expect-head', self.base]):
            self.assertTrue(subprocess.run(args, input=b'', capture_output=True, timeout=6).returncode)
        alias = [self.cli[0], '--db', notes, *pair[3:]]
        self.assertTrue(subprocess.run(alias, input=b'', capture_output=True, timeout=6).returncode)
        with notes.open('ab') as sink:
            for streams in (dict(stdout=sink, stderr=subprocess.PIPE), dict(stderr=sink, stdout=subprocess.PIPE)):
                self.assertTrue(subprocess.run(pair, input=b'', timeout=6, **streams).returncode)
            self.assertTrue(subprocess.run(pair+['--bad'], stderr=sink, timeout=6).returncode)
        self.assertEqual(notes.read_bytes(), before)
        for command in ['/follow why?', '/lookup X', '/diff', '/trace x']:
            self.assertTrue(subprocess.run(pair, input=command.encode(), capture_output=True, timeout=6).returncode)
        self.assertFalse(self.status()['runs'])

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

    def trace_fixture(self):
        self.source.write_text('def page_limit(x):\n    return x + 1\n')
        (self.repo/'service.py').write_text('from pages import page_limit as calc\ndef total(n):\n    return calc(n) * 2\n')
        test = self.repo/'test_service.py'
        test.write_text('from service import total\nassert total(6) == 14\n')
        base = self.commit()
        preview = json.loads(subprocess.check_output(self.cli + ['locate', 'page_limit', '--callers',
                                                                 '--repo', self.repo], timeout=6))
        endpoints = [i for i, row in enumerate(preview['retrieved'], 1)
                     if row['line'] == 2 and row['path'] in ('pages.py', 'test_service.py')]
        self.assertEqual(len(endpoints), 2)
        return base, test, preview, endpoints

    def test_trace_warns_when_grouped_direct_hints_overflow(self):
        for index in range(33):
            (self.repo/f'test_z{index}.py').write_text(
                'from pages import page_limit, __name__\nassert page_limit(1) == 2\n')
        self.trace_fixture()
        text = subprocess.check_output(self.command(1), input='/trace page_limit\n', text=True, timeout=8)
        self.assertIn('test_service.py:2', text)
        self.assertEqual(text.count('Direct test candidate:'), 32)
        self.assertIn('Direct test candidates truncated', text)
        self.assertFalse(self.status()['runs'])

    def test_trace_lists_direct_locations_without_substituting_them_for_the_endpoint(self):
        direct = self.repo/'test_pages.py'
        direct.write_text('from pages import page_limit\nassert page_limit(40) == 41\n')
        (self.repo/'other_test.py').write_text(direct.read_text())
        (self.repo/'test_decoy.py').write_text('from elsewhere import page_limit\nassert page_limit(2) == 3\n')
        base, downstream, preview, _ = self.trace_fixture()
        direct.write_text('uncommitted')
        trace = '/trace page_limit\n'
        substitute = [i for i, row in enumerate(preview['retrieved'], 1)
                      if row['line'] == 2 and row['path'] in ('pages.py', 'test_pages.py')]
        self.assertEqual(len(substitute), 2)
        requests = []
        with model_server([dict(action='read', start=1), dict(action='answer', text='partial', lines=substitute)],
                          requests=requests) as port:
            cmd = self.command(port)
            text = subprocess.check_output(cmd, input=trace, text=True, timeout=8)
            self.assertIn(base, text)
            self.assertIn('test_service.py:2', text)
            self.assertEqual(text.count('Direct test candidate:'), 2)
            self.assertNotIn('Direct test candidates truncated', text)
            for path in ('test_pages.py', 'other_test.py'):
                self.assertIn(f'{path}:2 (import at line 1)', text)
            for marker in ('uncommitted', 'test_decoy', 'page_limit(40)'):
                self.assertNotIn(marker, text)
            self.assertFalse(requests or self.status()['runs'])
            out = subprocess.run(cmd + ['--json'], input=trace+'/follow Which test?\n',
                                 text=True, capture_output=True, timeout=12)
            self.assertNotEqual(out.returncode, 0)
            self.assertEqual(json.loads(out.stdout), preview)
            self.assertEqual(len(requests), 2)
            downstream.unlink()
            self.commit()
            out = subprocess.run(cmd, input=trace, text=True, capture_output=True, timeout=8)
            self.assertTrue(out.returncode and not out.stdout)

    def test_trace_is_local_and_follow_requires_both_endpoints(self):
        base, test, preview, endpoints = self.trace_fixture()
        trace = '/trace page_limit\n'
        actions = [dict(action='read', start=1), dict(action='answer', text='ok', lines=endpoints)]
        requests = []
        with model_server(actions + response('partial') + response('12'), requests=requests) as port:
            cmd = self.command(port)
            text = subprocess.check_output(cmd, input=trace, text=True, timeout=8)
            for marker in (base, 'pages.py:2', 'total at service.py:3', 'test_service.py:2'):
                self.assertIn(marker, text)
            self.assertFalse(self.status()['runs'] or requests)
            data = trace + '/follow Which assertion?\n'
            out = subprocess.check_output(cmd + ['--json'], input=data, text=True, timeout=12)
            local, answer = map(json.loads, out.splitlines())
            self.assertEqual(local, preview)
            self.assertEqual(answer['usage']['calls'], 2)
            partial = subprocess.run(cmd + ['--json'], input=data, text=True, capture_output=True, timeout=12)
            self.assertTrue(partial.returncode)
            self.assertEqual(json.loads(partial.stdout), preview)
            out = subprocess.check_output(cmd + ['--json'], input=trace+'zone_size?', text=True, timeout=12)
            self.assertNotIn('caller_trace', json.loads(out.splitlines()[1]))
            (self.repo/'test_more.py').write_text(test.read_text())
            self.commit()
            for invalid in [trace, '/trace page_limit other', '/trace zone_size', '/trace']:
                r = subprocess.run(cmd, input=invalid, text=True, capture_output=True, timeout=8)
                self.assertTrue(r.returncode and not r.stdout)
        self.assertEqual(len(requests), 6)
        self.assertNotIn('/trace', json.dumps(requests))

    @unittest.skipUnless(os.name == 'posix', 'requires a pseudo-terminal')
    def test_interactive_review_withholds_partial_answer_then_accepts_new_question(self):
        head = self.commit()
        self.check_recovery(['--changes-since', self.base, '--expect-head', head], [1, 3])

    @unittest.skipUnless(os.name == 'posix', 'requires a pseudo-terminal')
    def test_interactive_trace_keeps_strict_scope_after_partial_answers(self):
        _, _, _, endpoints = self.trace_fixture()
        self.check_recovery([], endpoints, trace=True)

    def terminal(self):
        import pty
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)

        def prompt(marker=b'catd> '):
            data = b''
            deadline = time.monotonic() + 8
            while marker not in data:
                self.assertTrue(select.select([master], [], [], max(0, deadline - time.monotonic()))[0])
                data += os.read(master, 4096)
            return data

        return master, slave, prompt

    def check_recovery(self, extra, endpoints, trace=False):
        requests = []
        partial = [[i] for i in endpoints]
        actions = []
        for lines in partial + [endpoints]:
            text = 'complete-answer' if lines == endpoints else 'partial-answer'
            actions.extend([dict(action='read', start=1), dict(action='answer', text=text, lines=lines)])
        master, slave, prompt = self.terminal()
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + extra
            with subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave) as child:
                try:
                    prompt()
                    prefix = b'/follow ' if trace else b''
                    if trace:
                        os.write(master, b'/trace page_limit\n')
                        self.assertIn(b'test_service.py:2', prompt())
                        self.assertFalse(requests)
                    for i in range(len(partial)):
                        question = b'first-marker?' if i == 0 else b'Where is the return?'
                        os.write(master, prefix + question + b'\n')
                        withheld = prompt()
                        self.assertNotIn(b'partial-answer', withheld)
                        self.assertIn(b'Answer withheld', withheld)
                        self.assertIn(b'20 reported tokens', withheld)
                        if not trace:
                            self.assertIn(b'missing after' if i == 0 else b'missing before', withheld)
                        self.assertEqual(len(requests), 2 * (i + 1))
                    os.write(master, prefix + b'Show both locations.\n')
                    self.assertIn(b'complete-answer', prompt())
                    os.write(master, b'/quit\n')
                    self.assertEqual(child.wait(timeout=5), 0)
                finally:
                    if child.poll() is None:
                        child.kill()
        self.assertEqual(len(requests), 2 * (len(partial) + 1))
        self.assertNotIn('first-marker', json.dumps(requests[2:]))
        self.assertEqual([r['state'] for r in self.status()['runs']], ['failed'] * len(partial) + ['succeeded'])

    def document_command(self, port):
        return self.cli + ['chat', '--file', self.source, '--file', self.repo/'zones.py',
                           '--model', 'fixture', '--port', str(port)]

    @unittest.skipUnless(os.name == 'posix', 'requires a pseudo-terminal')
    def test_document_protocol_failure_does_not_retry_or_replay_history(self):
        master, slave, prompt = self.terminal()
        requests = []
        with model_server([dict(action='bad', text='private-response')] + response('recovered'),
                          requests=requests) as port:
            with subprocess.Popen(self.document_command(port), stdin=slave, stdout=slave, stderr=slave) as child:
                try:
                    prompt()
                    os.write(master, b'/rows 1 first-marker?\n')
                    failed = prompt()
                    self.assertIn(b'invalid model action', failed)
                    self.assertIn(b'10 reported tokens', failed)
                    self.assertNotIn(b'private-response', failed)
                    self.assertEqual(len(requests), 1)
                    self.assertEqual(self.status()['runs'][0]['state'], 'failed')
                    os.write(master, b'/rows 2 What is the function?\n')
                    self.assertIn(b'recovered', prompt())
                    os.write(master, b'/quit\n')
                    self.assertEqual(child.wait(timeout=5), 0)
                    self.assertIn(b'1/2 answered | 30 reported tokens | 3 calls', prompt(b'File 2 cited lines'))
                finally:
                    if child.poll() is None:
                        child.kill()
        self.assertEqual(len(requests), 3)
        for marker in ('private-response', 'first-marker', 'dirty checkout'):
            self.assertNotIn(marker, json.dumps(requests[1:]))
        self.assertEqual([r['state'] for r in self.status()['runs']], ['failed', 'succeeded'])

    def test_document_summary_counts_only_session_questions_and_real_citations(self):
        with model_server(response('prior')) as port:
            prior = subprocess.check_output(self.document_command(port), input='Prior?\n', text=True, timeout=8)
            self.assertNotIn('Document session', prior)
        actions = [dict(action='read', start=1), dict(action='answer', text='answer', lines=[1, 1])]
        with model_server(actions * 2, report_usage=False) as port:
            data = '/find zone_size\n/rows 1,2 First?\n/links 2,1\nSecond?\n/quit\n'
            out = subprocess.check_output(self.document_command(port), input=data, text=True, timeout=12)
        self.assertIn('Document session | 2/2 answered | 0 reported tokens | 4 calls | 4 missing usage reports', out)
        self.assertIn('File 1 cited lines: [1]', out)
        self.assertIn('File 2 cited lines: []', out)
        self.assertEqual(len(self.status()['runs']), 3)

    def test_document_failure_reports_usage_then_stops_redirected_input(self):
        for opts, actions, measured, expected in [
            ([], [dict(action='bad', text='private-response')], False, '1 missing usage reports'),
            (['--json'], [dict(action='read', start=1)] * 6, True, '60 reported tokens'),
        ]:
            requests = []
            with model_server(actions, requests=requests, report_usage=measured) as port:
                out = subprocess.run(self.document_command(port) + opts, input='First?\nIgnored?\n',
                                     text=True, capture_output=True, timeout=12)
            self.assertTrue(out.returncode and not out.stdout)
            self.assertIn(expected, out.stderr)
            self.assertNotIn('private-response', out.stderr)
            self.assertEqual(len(requests), len(actions))
        self.assertEqual([r['state'] for r in self.status()['runs']], ['failed', 'failed'])

    def test_diff_preview_is_local_pinned_and_separate_from_answer_usage(self):
        self.source.write_text('def page_limit():\n    return 42\n')
        (self.repo/'noise.py').write_text('# \x1b[2J\n')
        (self.repo/'test_private.py').write_text('private_marker = 15\n')
        head = self.commit()
        self.source.write_text('dirty checkout')
        flags = ['--changes-since', self.base, '--expect-head', head]
        requests = []
        actions = [dict(action='read', start=1), dict(action='answer', text='compared', lines=[2, 4])]
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + flags
            text = subprocess.check_output(cmd, input='/diff\n/quit\n', text=True, timeout=8)
            self.assertIn('[2] before changed pages.py:2', text)
            self.assertIn('[3] after context pages.py:1', text)
            self.assertIn('Omitted files: 2', text)
            for marker in ('private_marker', 'dirty checkout', '\x1b'):
                self.assertNotIn(marker, text)
            self.assertFalse(self.status()['runs'] or requests)
            data = subprocess.check_output(cmd + ['--json'], input='/diff\nWhat changed?\n', text=True, timeout=10)
        preview, answer = map(json.loads, data.splitlines())
        expected = subprocess.check_output(self.cli + ['changes', '--repo', self.repo, '--base', self.base], timeout=5)
        self.assertEqual(preview, json.loads(expected))
        self.assertEqual(answer['usage']['calls'], len(requests))
        self.assertEqual(len(requests), 2)
        self.assertNotIn('/diff', json.dumps(requests))
        self.assertEqual(self.source.read_text(), 'dirty checkout')

    def test_context_only_review_identifies_both_missing_sides(self):
        self.source.write_text('def page_limit():\n    return 42\n')
        head = self.commit()
        actions = [dict(action='read', start=1), dict(action='answer', text='unsupported', lines=[1, 3])]
        with model_server(actions) as port:
            cmd = self.command(port) + ['--changes-since', self.base, '--expect-head', head]
            out = subprocess.run(cmd, input='Compare?\n', capture_output=True, text=True, timeout=10)
        self.assertTrue(out.returncode and not out.stdout)
        self.assertIn('missing before and after', out.stderr)
        self.assertNotIn('unsupported', out.stderr)
        self.assertEqual(self.status()['runs'][0]['state'], 'failed')

    def test_local_diff_does_not_require_model_eligible_evidence(self):
        git(self.repo, 'restore', 'pages.py')
        (self.repo/'test_private.py').write_text('private_marker = 1\n')
        requests = []
        with model_server([], requests=requests) as port:
            for quote_heavy in (False, True):
                if quote_heavy:
                    (self.repo/'quoted.py').write_text('# ' + '"'*300 + '\n')
                head = self.commit()
                cmd = self.command(port) + ['--changes-since', self.base, '--expect-head', head]
                preview = subprocess.check_output(self.cli + ['changes', '--repo', self.repo, '--base', self.base], timeout=6)
                raw = subprocess.check_output(cmd + ['--json'], input=b'/diff\n/quit\n', timeout=8)
                self.assertEqual(raw, preview)
                self.assertEqual(json.loads(raw)['omitted'], 1)
                self.assertEqual(len(json.loads(raw)['files']), int(quote_heavy))
                text = subprocess.check_output(cmd, input='/diff\n/quit\n', text=True, timeout=8)
                self.assertIn('Omitted files: 1', text)
                self.assertNotIn('private_marker', text)
                question = subprocess.run(cmd, input='Review this', capture_output=True, text=True, timeout=8)
                self.assertTrue(question.returncode and not question.stdout)
        self.assertFalse(requests or self.status()['runs'])

    def test_review_session_is_limited_to_two_explicit_commits(self):
        self.source.write_text('limit = 40\n')
        (self.repo/'zones.py').write_text('zone = 15\n')
        (self.repo/'test_private.py').write_text('private_marker = 44\n')
        head = self.commit()
        self.source.write_text('dirty checkout')
        flags = ['--changes-since', self.base, '--expect-head', head]
        requests = []
        actions = [dict(action='read', start=1), dict(action='answer', text='compared', lines=list(range(1, 7)))]
        with model_server(actions * 3, requests=requests) as port:
            cmd = self.command(port) + flags
            out = subprocess.check_output(cmd + ['--json'], input='first-marker?\nSecond?\n', text=True, timeout=12)
            human = subprocess.check_output(cmd, input='What changed?\n', text=True, timeout=8)
        self.assertEqual(len(requests), 6)
        self.assertNotIn('first-marker', json.dumps(requests[2:]))
        for marker in ('private_marker', 'dirty checkout'):
            self.assertNotIn(marker, out + human + json.dumps(requests))
        self.assertIn('[1] before pages.py:1', human)
        self.assertIn('[6] after zones.py:1', human)
        self.assertIn('Changed lines cited: 6/6 in preview', human)
        self.assertNotIn('Uncited:', human)
        self.assertIn('Omitted files: 1', human)
        first, second = map(json.loads, out.splitlines())
        for row in (first, second):
            self.assertEqual((row['base'], row['head'], row['usage']['calls']), (self.base, head, 2))
            self.assertEqual({e['revision'] for e in row['evidence']}, {self.base, head})
            self.assertEqual({e['path'] for e in row['evidence']}, {'pages.py', 'zones.py'})
        self.assertEqual(self.status()['totals']['calls'], 6)

    def test_filtered_diff_keeps_full_indices_and_does_not_select_model_input(self):
        self.source.write_text('# LIMIT\nLIMIT = 30\n')
        base = self.commit()
        self.source.write_text('# LIMIT\nLIMIT = 75\n')
        (self.repo/'LIMIT.py').write_text('LIMIT_MS = 5\n')
        (self.repo/'test_private.py').write_text('LIMIT = 999\n')
        head = self.commit()
        self.source.write_text('LIMIT = 1000\n')
        requests = []
        actions = [dict(action='read', start=1), dict(action='answer', text='changed', lines=[3, 5])]
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + ['--changes-since', base, '--expect-head', head, '--json']
            data = subprocess.check_output(cmd, input='/diff LIMIT\n/diff OTHER\nWhat changed?\n',
                                           text=True, timeout=12)
        view, empty, answer = map(json.loads, data.splitlines())
        self.assertEqual((view['base'], view['head'], view['symbol'], view['omitted']), (base, head, 'LIMIT', 1))
        self.assertEqual([r['index'] for r in view['matches']], [3, 5])
        self.assertEqual([r['text'] for r in view['matches']], ['LIMIT = 30\n', 'LIMIT = 75\n'])
        self.assertEqual(empty['matches'], [])
        self.assertNotIn('selected_rows', answer)
        self.assertEqual(len(requests), 2)
        self.assertEqual(len(self.status()['runs']), 1)
        self.assertIn('LIMIT_MS', json.dumps(requests))
        for marker in ('/diff', 'OTHER', 'LIMIT = 999', 'LIMIT = 1000'):
            self.assertNotIn(marker, json.dumps(requests))

    def test_review_row_pairs_compare_local_literals_without_model_access(self):
        self.source.write_text('LIMIT = 40\nWAIT = 3\n')
        client = self.repo/'client.ts'
        client.write_text('export const limit = 32;\n')
        base = self.commit()
        self.source.write_text('LIMIT = 12\nWAIT = 5\n')
        client.write_text('export const limit = 44;\n')
        (self.repo/'test_hidden.py').write_text('LIMIT = 999\n')
        head = self.commit()
        self.source.write_text('LIMIT = 666\n')
        cmd = self.command(1) + ['--changes-since', base, '--expect-head', head]
        selection = '/rows  3,5,1,2,4,6\n'
        output = subprocess.check_output(cmd + ['--json'], input='/diff LIMIT\n'+selection, text=True, timeout=10)
        filtered, report = map(json.loads, output.splitlines())
        self.assertEqual((report['base'], report['head'], report['omitted']), (base, head, 1))
        self.assertEqual(report['evidence'][:2], filtered['matches'])
        self.assertEqual([r['index'] for r in report['evidence']], [3, 5, 1, 2, 4, 6])
        self.assertEqual(report['values'], [
            dict(path='pages.py', name='LIMIT', before=40, after=12, delta=-28),
            dict(path='client.ts', name='limit', before=32, after=44, delta=12),
            dict(path='pages.py', name='WAIT', before=3, after=5, delta=2)])
        text = subprocess.check_output(cmd, input=selection, text=True, timeout=10)
        self.assertIn('[3] before pages.py:1 = 40 -> [5] after pages.py:1 = 12 | delta -28', text)
        self.assertIn('delta +12', text)
        for invalid in ['1,2,3', '1,5', '3,6', '2,1', '1,2,1,2', '1,2,3,6']:
            out = subprocess.run(cmd, input=f'/rows {invalid}\n', capture_output=True, text=True, timeout=8)
            self.assertTrue(out.returncode and not out.stdout)
        self.commit()
        stale = subprocess.run(cmd, input=selection, capture_output=True, text=True, timeout=8)
        self.assertTrue(stale.returncode and not stale.stdout)
        self.assertFalse(self.status()['runs'])

    def test_selected_literal_order_is_an_advisory_check_without_rewriting(self):
        self.source.write_text('LIMIT = 18\n')
        base = self.commit()
        self.source.write_text('LIMIT = 27\n')
        head = self.commit()
        self.source.write_text('LIMIT = 99\n')
        requests = []
        actions = []
        for text in ['27, 18', '27, 18', '27, 18', '27, 18', 'before 18, after 27']:
            actions.extend([dict(action='read', start=1), dict(action='answer', text=text, lines=[2, 1])])
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + ['--changes-since', base, '--expect-head', head]
            question = '/rows 1,2 Values?\n'
            human = subprocess.check_output(cmd, input=question, text=True, timeout=10)
            self.assertTrue(human.startswith('27, 18\n'))
            self.assertIn('Warning: answer numbers differ', human)
            data = subprocess.check_output(cmd + ['--json'], input=question+'/rows 2,1 Values?\nValues?\n'+question,
                                           text=True, timeout=18)
        mismatch, match, ordinary, prose = map(json.loads, data.splitlines())
        self.assertEqual(mismatch['text'], '27, 18')
        self.assertEqual(mismatch['selected_literal_order'], 'differs')
        self.assertEqual(match['selected_literal_order'], 'matches')
        self.assertNotIn('selected_literal_order', ordinary)
        self.assertNotIn('selected_literal_order', prose)
        self.assertEqual(len(requests), 10)
        self.assertNotIn('LIMIT = 99', json.dumps(requests))
        self.assertEqual(self.status()['totals']['calls'], 10)

    def test_review_row_selection_is_scoped_to_one_question(self):
        self.source.write_text('def page_limit():\n    return 42\n')
        (self.repo/'zones.py').write_text('def zone_size():\n    return 99\n')
        head = self.commit()
        flags = ['--changes-since', self.base, '--expect-head', head]
        requests = []
        read = dict(action='read', start=1)
        answer = dict(action='answer', text='compared', lines=[2, 4])
        actions = [dict(action='find', needle='zones.py'), read, answer, read, answer,
                   read, dict(answer, lines=[2, 8]), read, answer]
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + flags
            for selection in ('0,4', '2,9', '1,4', '2,3', '2,2,4', '2,,4', '+2,4', '2,4 /lookup'):
                bad = subprocess.run(cmd, input=f'/rows {selection} Compare?\n', capture_output=True, text=True, timeout=8)
                self.assertTrue(bad.returncode and not bad.stdout)
            self.assertFalse(requests or self.status()['runs'])
            question = '/rows 2,4 Compare?\n'
            data = subprocess.check_output(cmd + ['--json'], input=question+'All changes?\n', text=True, timeout=10)
            selected, full = map(json.loads, data.splitlines())
            self.assertEqual(selected['selected_rows'], [2, 4])
            self.assertEqual([e['index'] for e in selected['evidence']], [2, 4])
            self.assertNotIn('selected_rows', full)
            self.assertNotIn('zone_size', json.dumps(requests[:3]))
            self.assertNotIn('return 99', json.dumps(requests[:3]))
            self.assertIn('return 99', json.dumps(requests[3:]))
            unseen = subprocess.run(cmd, input=question, capture_output=True, text=True, timeout=10)
            self.assertTrue(unseen.returncode and not unseen.stdout)
            self.assertIn('not observed', unseen.stderr)
            text = subprocess.check_output(cmd, input=question, text=True, timeout=10)
            self.assertIn('[4] after pages.py:2 | ', text)
            self.assertIn('return 42', text)
            self.assertNotIn('return 99', text)
        self.assertEqual(len(requests), 9)

    def test_review_lookup_links_only_head_locations_in_last_displayed_diff(self):
        self.source.write_text('LIMIT = 7\nRATE = 2\n')
        (self.repo/'client.py').write_text('from pages import LIMIT\n')
        (self.repo/'test_hidden.py').write_text('LIMIT = 999\n')
        base = self.commit()
        self.source.write_text('LIMIT = 8\nRATE = 2\n')
        head = self.commit()
        self.source.write_text('LIMIT = 1000\n')
        cmd = self.command(1) + ['--changes-since', base, '--expect-head', head]
        data = ('/lookup LIMIT\n/diff\n/lookup LIMIT\n/lookup RATE\n'
                '/diff LIMIT\n/lookup RATE\n/lookup LIMIT\n/diff OTHER\n/lookup LIMIT\n')
        text = subprocess.check_output(cmd, input=data, text=True, timeout=12)
        matches = [line.strip() for line in text.splitlines() if line.startswith('  ')]
        self.assertEqual([line for line in matches if line.startswith('[')], [
            '[3] after changed pages.py:1 | "LIMIT = 8"',
            '[4] after context pages.py:2 | "RATE = 2"',
            '[3] after changed pages.py:1 | "LIMIT = 8"'])
        self.assertEqual(sum(line.startswith('client.py:1') for line in matches), 4)
        self.assertNotIn('LIMIT = 999', text)
        self.assertNotIn('LIMIT = 1000', text)
        self.assertFalse(self.status()['runs'])

    def test_review_lookup_never_forwards_unchanged_matches(self):
        (self.repo/'client.py').write_text('MAX_WAIT = 30\n# adjacent_marker\n')
        (self.repo/'secret.py').write_text('MAX_WAIT = 999\n')
        base = self.commit()
        self.source.write_text('timeout = 75\n')
        head = self.commit()
        requests = []
        actions = [dict(action='read', start=1), dict(action='answer', text='ok', lines=[1, 2])]
        with model_server(actions, requests=requests) as port:
            cmd = self.command(port) + ['--changes-since', base, '--expect-head', head, '--json']
            data = '/lookup MAX_WAIT\n/lookup MISSING\nWhat changed?\n'
            result = subprocess.check_output(cmd, input=data, text=True, timeout=15)
        lookup, missing, answer = map(json.loads, result.splitlines())
        self.assertEqual((lookup['head'], lookup['symbol']), (head, 'MAX_WAIT'))
        self.assertEqual([m['excerpt'] for m in lookup['matches']], ['MAX_WAIT = 30'])
        self.assertFalse(missing['matches'])
        self.assertEqual(len(requests), 2)
        self.assertEqual(len(self.status()['runs']), 1)
        for marker in ('MAX_WAIT', '/lookup', 'client.py', 'MISSING', 'adjacent_marker'):
            self.assertNotIn(marker, json.dumps([requests, answer]))

    def test_review_lookup_rejects_excess_matches_without_partial_output(self):
        (self.repo/'limits.py').write_text('MAX_WAIT = 1\n' * 33)
        head = self.commit()
        cmd = self.command(1) + ['--changes-since', self.base, '--expect-head', head]
        result = subprocess.run(cmd, input='/lookup MAX_WAIT\n', text=True, capture_output=True, timeout=12)
        self.assertTrue(result.returncode and not result.stdout)
        self.assertIn('too many local matches', result.stderr)
        self.assertFalse(self.status()['runs'])

    def test_review_counts_only_changed_citations_and_names_visible_gaps(self):
        self.source.write_text('def page_limit():\n    return 40\n')
        (self.repo/'zones.py').unlink()
        (self.repo/'routes.py').write_text('TIMEOUT = 8\n')
        (self.repo/'test_private.py').write_text('private_marker = 1\n')
        head = self.commit()
        flags = ['--changes-since', self.base, '--expect-head', head]
        actions = [dict(action='read', start=1), dict(action='answer', text='compared', lines=[1, 2, 4])]
        with model_server(actions * 2) as port:
            cmd = self.command(port) + flags
            text = subprocess.check_output(cmd, input='Compare?\n', text=True, timeout=10)
            raw = subprocess.check_output(cmd + ['--json'], input='Compare?\n', text=True, timeout=10)
        self.assertIn('Changed lines cited: 2/5 in preview', text)
        self.assertIn('Uncited: before zones.py (2)', text)
        self.assertIn('Uncited: after routes.py (1)', text)
        self.assertIn('Omitted files: 1', text)
        self.assertNotIn('private', text + raw)
        self.assertNotIn('Uncited:', raw)
        self.assertEqual(json.loads(raw)['usage']['calls'], 2)

    def test_review_rejects_stale_or_partial_scope_and_incomplete_citations(self):
        head = self.commit()
        flags = ['--changes-since', self.base, '--expect-head', head]
        requests = []
        with model_server(response('one side'), requests=requests) as port:
            for opts, q in [(flags[:2], 'question'), (flags[2:], 'question'), (flags, '/follow why?'),
                            (flags[:-1] + [self.base], 'question'), (flags, '/clear')]:
                proc = subprocess.run(self.command(port) + opts, input=q, text=True, capture_output=True, timeout=6)
                self.assertTrue(proc.returncode and not proc.stdout)
            self.assertFalse(requests)
            proc = subprocess.run(self.command(port) + flags, input='Compare?\nNext?\n', text=True,
                                  capture_output=True, timeout=8)
        self.assertTrue(proc.returncode and not proc.stdout)
        self.assertIn('each available side', proc.stderr)
        self.assertEqual(len(requests), 2)
        self.assertEqual(self.status()['active'], 0)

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
