"""Exercise the real CLI with an undrained Unix terminal and a loopback fixture."""
from evals.fixture import model_server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


@unittest.skipUnless(os.name == 'posix' and os.getenv('CATD_REPAIR_BINARY'), 'needs a Unix CLI')
class TerminalOutput(unittest.TestCase):
    def test_full_terminal_releases_proposal_lock(self):
        import fcntl
        import tty
        replies = iter([dict(action='read', start=1),
                        dict(action='replace', start=1, end=1, replacement=['new'], text='edit')])

        with tempfile.TemporaryDirectory() as tmp, model_server(replies) as port:
            source = Path(tmp) / 'source.txt'
            source.write_text('海'*4096, encoding='utf8')
            cli = [os.environ['CATD_REPAIR_BINARY'], '--db', str(Path(tmp)/'db'), '--json']
            master, slave = os.openpty()
            try:
                tty.setraw(slave)
                os.set_blocking(slave, False)
                with self.assertRaises(BlockingIOError):
                    for _ in range(1024):
                        os.write(slave, b'x'*4096)
                os.set_blocking(slave, True)
                result = subprocess.run(cli + ['ask', 'edit', '--propose', '--file', str(source), '--model',
                                               'fixture', '--port', str(port)],
                                        stdout=slave, stderr=subprocess.PIPE, timeout=10)
                self.assertTrue(os.get_blocking(slave))
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b'output stalled', result.stderr)
                with source.open('r+') as handle:
                    fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                status = json.loads(subprocess.check_output(cli + ['status'], timeout=5))
                self.assertEqual(status['runs'][0]['state'], 'failed')
            finally:
                os.close(slave)
                os.close(master)

    @unittest.skipUnless(sys.platform in ('linux', 'darwin'), 'Linux or macOS PTY')
    def test_master_is_rejected_without_sending_input_to_the_slave(self):
        import select
        import tty
        replies = [dict(action='read', start=1), dict(action='answer', text='42', lines=[1])]
        with tempfile.TemporaryDirectory() as tmp, model_server(replies) as port:
            source = Path(tmp) / 'source.txt'
            source.write_text('answer = 42', encoding='utf8')
            cli = [os.environ['CATD_REPAIR_BINARY'], '--db', str(Path(tmp)/'db'), '--json']
            master, slave = os.openpty()
            try:
                tty.setraw(slave)
                result = subprocess.run(cli + ['ask', 'answer', '--file', str(source), '--model',
                                               'fixture', '--port', str(port)], stdout=master,
                                        stderr=subprocess.PIPE, timeout=10)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b'refusing PTY master', result.stderr)
                self.assertFalse(select.select([slave], [], [], 0)[0])
                status = json.loads(subprocess.check_output(cli + ['status'], timeout=5))
                self.assertEqual(status['runs'][0]['state'], 'failed')
            finally:
                os.close(slave)
                os.close(master)

    def test_replaced_source_is_protected_from_errors_and_usage_warnings(self):
        for failure in (True, False):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                source = Path(tmp) / 'input'
                log = Path(tmp) / 'log'
                source.write_text('limit = 40', encoding='utf8')
                log.write_bytes(b'replacement')

                def replies():
                    yield dict(action='read', start=1)
                    source.unlink()
                    os.link(log, source)
                    yield dict(action='invalid') if failure else dict(action='answer', text='40', lines=[1])

                with log.open('ab') as stderr, model_server(replies(), report_usage=False) as port:
                    cli = [os.environ['CATD_REPAIR_BINARY'], '--db', str(Path(tmp)/'db')]
                    result = subprocess.run(cli + ['ask', 'read', '--file', str(source), '--model',
                                                  'fixture', '--port', str(port)], stderr=stderr,
                                            stdout=subprocess.PIPE, timeout=10)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(source.read_bytes(), b'replacement')
