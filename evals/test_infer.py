"""Read-only focus discovery in synthetic Git checkouts."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.fixture import model_server
from evals.project import git


INFER = '--infer-focus'
QUESTION = 'How is Parcel Weight calculated?'
READ = dict(action='read', start=1)
ANSWER = dict(action='answer', text='calculation', lines=[2])


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
class InferFocus(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name).resolve()/'repo'
        self.repo.mkdir()
        git(self.repo, 'init', '--template=', '-q')
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--json', '--db', self.repo.parent/'ledger']
        (self.repo/'cost.py').write_text('def parcel_weight(x):\n    return x // 5\n')
        (self.repo/'noise.py').write_text('def parcel_width(x):\n    return 333\n')

    def commit(self):
        git(self.repo, 'add', '.')
        git(self.repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case')
        return git(self.repo, 'rev-parse', 'HEAD')

    def ask(self, port, *flags, question=QUESTION):
        return subprocess.run(self.cli + ['ask', question, '--repo', self.repo, '--model', 'fixture',
                              '--port', str(port), *flags], text=True, capture_output=True, timeout=15)

    def test_only_literal_results_reach_the_model(self):
        for hidden in ['.hidden.py', '.tools/other.py', 'sub/.hidden.py']:
            path = self.repo/hidden
            path.parent.mkdir(exist_ok=True)
            path.write_text('def parcel_weight(x):\n    return 99\n')
        if os.name != 'nt':
            (self.repo/'alias.py').symlink_to('cost.py')
        base = self.commit()
        (self.repo/'cost.py').write_text('DIRTY')
        (self.repo/'extra.py').write_text('def parcel_weight(x):\n    return 77\n')
        requests = []
        with model_server([READ, ANSWER] * 2, requests=requests) as port:
            self.assertIn('supply --focus', self.ask(port).stderr)
            inferred = self.ask(port, INFER)
            explicit = self.ask(port, '--focus', 'parcel_weight')
        self.assertEqual(inferred.returncode, 0, inferred.stderr)
        a, b = json.loads(inferred.stdout), json.loads(explicit.stdout)
        self.assertEqual(a.pop('inferred_focus'), 'parcel_weight')
        self.assertEqual(a['base'], base)
        self.assertNotEqual(a.pop('run_id'), b.pop('run_id'))
        self.assertEqual(a, b)
        self.assertEqual({row['path'] for row in a['retrieved']}, {'cost.py'})
        self.assertEqual(requests[:2], requests[2:])
        for marker in ('parcel_width', 'noise.py', 'DIRTY', str(self.repo)):
            self.assertNotIn(marker, json.dumps(requests) + inferred.stdout)

    def test_chain_guard_still_applies(self):
        (self.repo/'fee.py').write_text('from cost import parcel_weight\ndef price(x):\n    return parcel_weight(x)\n')
        (self.repo/'test_fee.py').write_text('from fee import price\nassert price(11) == 2\n')
        self.commit()
        with model_server([READ, ANSWER, READ, dict(ANSWER, lines=[2, 7])]) as port:
            flags = (INFER, '--callers', '--require-chain-citations')
            self.assertIn('cite the complete', self.ask(port, *flags).stderr)
            out = self.ask(port, *flags, question='Parcel weight 在哪里计算？')
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['inferred_focus'], 'parcel_weight')

    def test_abstention_and_conflicts_never_call_the_model(self):
        base = self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            for extra in [('--focus', 'parcel_weight'), ('--changes-since', base, '--expect-head', base)]:
                self.assertEqual(self.ask(port, INFER, *extra).returncode, 2)
            for question in ['parcel_weight', '退款总额', 'Weight parcel?', 'Parcel or weight?', 'parcel ' * 33 + 'weight']:
                self.assertNotEqual(self.ask(port, INFER, question=question).returncode, 0)
            self.assertIn('--focus', self.ask(port, INFER, question='Parcel weight and parcel width?').stderr)
            for name in ['parcel_weight', 'weight_parcel', 'parcel_weight ']:
                (self.repo/'other.py').write_text(f'async def {name}(x):\n    return 42\n')
                self.commit()
                out = self.ask(port, INFER)
                self.assertNotEqual(out.returncode, 0)
                self.assertIn('--focus', out.stderr)
        self.assertFalse(requests)

    def test_discovery_and_evidence_share_the_limit(self):
        (self.repo/'noise.py').write_text(''.join(f'def unused_{i}(x): pass\n' for i in range(1100)))
        (self.repo/'many.py').write_text(('# parcel_weight ' + 'x' * 405 + '\n') * 90)
        self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            self.assertIn('narrow the focus', self.ask(port, INFER).stderr)
            (self.repo/'noise.py').write_text('def unrelated(x): pass\n' * 1600)
            self.commit()
            self.assertIn('supply --focus', self.ask(port, INFER).stderr)
        self.assertFalse(requests)
