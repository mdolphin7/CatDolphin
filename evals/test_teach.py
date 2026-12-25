"""Exercise training with an offline model that omits all usage reports."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.fixture import model_server


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'needs a local CLI')
class Teach(unittest.TestCase):
    def exercise(self, blocked):
        values = ['3', '11', '24']
        replies = [action for n in values for action in (
            dict(action='read', start=1), dict(action='answer', text=n, lines=[1]))]
        with tempfile.TemporaryDirectory() as tmp, model_server(replies, report_usage=False) as port:
            cli = [os.environ['CATD_REPAIR_BINARY'], '--db', str(Path(tmp)/'db'), '--json']
            args = ['teach', 'limit', '--project', tmp, '--model', 'fixture', '--port', str(port)]
            payload = json.dumps(['limit = ' + n for n in values]).encode()
            reader, writer = os.pipe()
            try:
                if blocked:
                    os.set_blocking(writer, False)
                    for size in (4096, 1):
                        with self.assertRaises(BlockingIOError):
                            for _ in range(4096):
                                os.write(writer, b'x' * size)
                    os.set_blocking(writer, True)
                result = subprocess.run(cli + args, input=payload, timeout=10, stderr=subprocess.PIPE,
                                        stdout=writer if blocked else subprocess.PIPE)
            finally:
                os.close(writer)
                os.close(reader)
            if blocked:
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b'output stalled', result.stderr)
            else:
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertTrue(json.loads(result.stdout)['learned'])
            status = json.loads(subprocess.check_output(cli + ['status'], timeout=5))
            self.assertEqual(status['active'], 0)
            self.assertEqual([r['state'] for r in status['runs']], ['succeeded'] * 4)
            self.assertEqual(status['totals']['unreported_calls'], 6)
            self.assertEqual(status['totals']['calls'], 0)
            hit = subprocess.check_output(cli + ['skill', 'run', 'limit', '--project', tmp],
                                          input=b'limit = 125', timeout=5)
            self.assertEqual(json.loads(hit)['hit']['answer'], '125')

    def test_missing_usage_still_leaves_an_answer_budget(self):
        self.exercise(False)

    @unittest.skipUnless(os.name == 'posix', 'requires nonblocking pipe setup')
    def test_blocked_receipt_exits_after_committing_rule(self):
        self.exercise(True)
