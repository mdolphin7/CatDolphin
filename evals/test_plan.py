"""CLI tests with one synthetic project and an explicitly supplied plan."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.fixture import model_server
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

    def test_multiple_tasks_and_missing_usage(self):
        for name, change in [('hour', '(x + 1) % 24'), ('step', 'x + 2')]:
            action = dict(line=2, replacement='return '+change)
            with model_server([action]) as port:
                out = self.invoke(self.plan, name, port)
            self.assertEqual(out.returncode, 0, out.stderr)
            result = json.loads(out.stdout)
            self.assertEqual(result['base'], self.plan['base'])
            self.assertEqual(result['file'], name+'.py')
            self.assertEqual(result['holdout_tests'], 1)
            self.assertIn('+    return '+change, result['patch'])
        with model_server([action], report_usage=False) as port:
            out = self.invoke(self.plan, 'step', port)
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('complete usage', out.stderr)
        self.assertFalse(out.stdout)
        status = json.loads(subprocess.check_output(self.cli+['status'], timeout=5))
        self.assertEqual(status['totals']['unreported_calls'], 1)
        self.assertEqual(status['runs'][-1]['state'], 'failed')
        self.assertFalse(git(self.root, 'status', '--porcelain'))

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
