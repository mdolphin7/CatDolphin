"""Publication checks use only synthetic committed lines and loopback replies."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.fixture import model_server
from evals.project import git


STRICT = '--require-chain-citations'
READ = dict(action='read', start=1)


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
class ChainCitations(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()/'repo'
        self.root.mkdir()
        git(self.root, 'init', '--template=', '-q')
        self.cli = [os.environ['CATD_REPAIR_BINARY'], '--json', '--db', self.root.parent/'ledger']
        self.files = {
            'base.py': 'def scale(x):\n    return x * 3\n',
            'fee.py': 'from base import scale as calc\ndef price(x):\n    return calc(x) + 1\n',
            'test_fee.py': 'from fee import price\nassert price(2) == 7\n',
        }
        self.commit()

    def commit(self, **changes):
        for path, text in (self.files | changes).items():
            (self.root/path).write_text(text)
        git(self.root, 'add', '.')
        git(self.root, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case')

    def ask(self, port, *flags, symbol='scale'):
        return subprocess.run(self.cli + ['ask', 'Cite the calculation and assertion', '--repo', self.root,
                              '--focus', symbol, '--model', 'fixture', '--port', str(port), *flags],
                              text=True, capture_output=True, timeout=15)

    def totals(self):
        return json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['totals']

    def test_only_both_endpoints_publish_and_rejections_keep_usage(self):
        (self.root/'base.py').write_text('DIRTY')
        actions = []
        for lines in [[2], [7], [2, 2], [1, 5], [7, 2], [2]]:
            actions.extend([READ, dict(action='answer', text='claim', lines=lines)])
        requests = []
        with model_server(actions, requests=requests) as port:
            for _ in range(4):
                out = self.ask(port, '--callers', STRICT)
                self.assertNotEqual(out.returncode, 0)
                self.assertEqual(out.stdout, '')
                self.assertIn('cite the complete', out.stderr)
            self.assertEqual(self.totals()['calls'], 8)
            out = self.ask(port, '--callers', STRICT)
            self.assertEqual(out.returncode, 0, out.stderr)
            rows = json.loads(out.stdout)['retrieved']
            self.assertEqual([r['excerpt'] for r in rows if r['cited']], ['    return x * 3', 'assert price(2) == 7'])
            self.assertEqual(self.ask(port, '--callers').returncode, 0)
        self.assertEqual(requests[-4:-2], requests[-2:])
        self.assertNotIn('DIRTY', json.dumps(requests))

    def test_no_observation_no_publication(self):
        with model_server([dict(action='answer', text='claim', lines=[2, 7])], report_usage=False) as port:
            out = self.ask(port, '--callers', STRICT)
        self.assertNotEqual(out.returncode, 0)
        self.assertEqual(out.stdout, '')
        self.assertEqual(self.totals()['unreported_calls'], 1)

    def test_preflight_without_inference(self):
        requests = []
        with model_server([], requests=requests) as port:
            self.assertIn('--callers', self.ask(port, STRICT).stderr)
            for path, text in [
                ('base.py', '@replace\n' + self.files['base.py']),
                ('base.py', self.files['base.py'] + 'ｓｃａｌｅ = lambda x: 100\n'),
                ('base.py', self.files['base.py'] + 'scale = lambda x: 100\n'),
                ('fee.py', self.files['fee.py'] + 'price = lambda x: 100\n'),
                ('test_fee.py', 'from fee import price\n"""\nassert price(2) == 7\n"""\n'),
                ('base.py', '"""\n' + self.files['base.py'] + '"""\n'),
                ('fee.py', '"""\n' + self.files['fee.py'] + '"""\n'),
                ('test_fee.py', '"""\n' + '\n' * 5 + self.files['test_fee.py'] + '\n' * 5 + '"""\n'),
                ('base.py', 'def scale(x):\n    pass\n'),
                ('base.py', 'def scale(x):\n    return (\n        x)\n'),
                ('base.py', self.files['base.py'] * 2),
                ('test_fee.py', 'from fee import price\n'),
                ('test_fee.py', self.files['test_fee.py'] + 'assert price(1) == 4\n'),
                ('fee.py', 'from base import scale\ndef price(scale):\n    return scale(2)\n'),
                ('test_fee.py', 'from fee import price\nprice = other\nassert price(2) == 7\n'),
                ('test_fee.py', 'from fee import price\nassert price(\n    2) == 7\n'),
                ('fee.py', self.files['fee.py'].replace('price(x)', 'price(calc)')),
                ('fee.py', 'from base import scale\ndef price(x):\n    return scale(x)\ndef tax(x):\n    return scale(x)\n'),
                ('base.py', 'from fee import price\ndef scale(x):\n    return price(x)\n'),
            ]:
                with self.subTest(text=text):
                    self.commit(**{path: text})
                    out = self.ask(port, '--callers', STRICT)
                    self.assertIn('expected one complete', out.stderr)
                    self.assertEqual(out.stdout, '')
        self.assertFalse(requests)
        self.assertEqual(self.totals()['calls'], 0)

    def test_later_search_can_establish_prefix_for_a_duplicate_row(self):
        self.commit(**{'test_fee.py': 'from fee import price\n\n\n\nassert price(2) == 7\n# scale\n'})
        lookup = json.loads(subprocess.check_output(self.cli + ['locate', 'scale', '--repo', self.root, '--callers']))
        lines = [i for i, r in enumerate(lookup['retrieved'], 1) if (r['path'], r['line']) in
                 [('base.py', 2), ('test_fee.py', 5)]]
        self.assertEqual(len(lines), 2)
        with model_server([READ, dict(action='answer', text='claim', lines=lines)]) as port:
            out = self.ask(port, '--callers', STRICT)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(sum(r['cited'] for r in json.loads(out.stdout)['retrieved']), 2)

    def test_ambiguous_module_with_noncanonical_definition(self):
        requests = []
        (self.root/'src').mkdir()
        with model_server([], requests=requests) as port:
            for definition in ['def scale (x):', 'def\t scale(x):', 'async def scale(x):']:
                self.commit(**{'src/base.py': definition + '\n    return x * 100\n'})
                out = self.ask(port, '--callers', STRICT)
                self.assertIn('expected one complete', out.stderr)
                self.assertEqual(out.stdout, '')
            (self.root/'src/base.py').unlink()
            self.commit(**{'src/fee.py': 'price = lambda x: 100\n'})
            out = self.ask(port, '--callers', STRICT)
            self.assertIn('expected one complete', out.stderr)
            self.assertEqual(out.stdout, '')
        self.assertFalse(requests)
        self.assertEqual(self.totals()['calls'], 0)

    def test_wildcard_can_replace_a_link_even_after_the_wrapper(self):
        requests = []
        with model_server([], requests=requests) as port:
            for location in ['before', 'after', 'source', 'test']:
                wildcard = 'from math import*\n'
                source = 'def sqrt(x):\n    return x * 3\n'
                wrapper = 'from base import sqrt\n'
                test = 'from fee import price\n'
                if location == 'before':
                    wrapper += 'from math import *\n'
                wrapper += 'def price(x):\n    return sqrt(x) + 1\n'
                if location == 'after':
                    wrapper += wildcard
                if location == 'source':
                    source += wildcard
                if location == 'test':
                    test += wildcard
                self.commit(**{'base.py': source, 'fee.py': wrapper, 'test_fee.py': test + 'assert price(4) == 3\n'})
                out = self.ask(port, '--callers', STRICT, symbol='sqrt')
                self.assertIn('expected one complete', out.stderr)
                self.assertEqual(out.stdout, '')
        self.assertFalse(requests)
        self.assertEqual(self.totals()['calls'], 0)

    def test_grouped_direct_overflow_does_not_truncate_a_complete_chain(self):
        self.files['base.py'] += 'UNIT = 3\n'
        direct = {f'test_z{i}.py': 'from base import scale, UNIT\nassert scale(1) == UNIT\n'
                  for i in range(33)}
        self.commit(**direct)
        actions = [READ, dict(action='read', start=73), dict(action='answer', text='claim', lines=[2, 74])]
        with model_server(actions) as port:
            out = self.ask(port, '--callers', STRICT)
            self.assertEqual(out.returncode, 0, out.stderr)
            report = json.loads(out.stdout)
            self.assertEqual(len(report['candidates']), 32)
            self.assertTrue(report['candidates_truncated'])
            self.assertFalse(report['caller_trace']['truncated'])
            self.assertEqual([r['excerpt'] for r in report['retrieved'] if r['cited']],
                             ['    return x * 3', 'assert price(2) == 7'])
            self.commit(**dict.fromkeys(direct, 'from base import scale\nassert scale(1) == 3\n'))
            self.assertIn('expected one complete', self.ask(port, '--callers', STRICT).stderr)
        self.assertEqual(self.totals()['calls'], 3)

    def test_single_import_limit_counts_matches_hidden_by_grouped_hints(self):
        self.files['base.py'] += 'UNIT = 3\n'
        single = 'from base import scale\nassert scale(1) == 3\n'
        direct = {f'test_z{i}.py': single for i in range(32)}
        direct['test_a.py'] = 'from base import scale, UNIT\nassert scale(1) == UNIT\n'
        self.commit(**direct)
        actions = [READ, dict(action='read', start=73), dict(action='answer', text='claim', lines=[2, 74])]
        actions.extend([READ, dict(action='answer', text='partial', lines=[2, 8])])
        with model_server(actions) as port:
            out = self.ask(port, '--callers', STRICT)
            self.assertEqual(out.returncode, 0, out.stderr)
            report = json.loads(out.stdout)
            self.assertTrue(report['candidates_truncated'])
            self.assertEqual(report['retrieved'][7]['path'], 'test_a.py')
            self.assertEqual(report['retrieved'][7]['line'], 2)
            partial = self.ask(port, '--callers', STRICT)
            self.assertTrue(partial.returncode and not partial.stdout)
            self.assertIn('cite the complete', partial.stderr)
            self.commit(**{'test_z32.py': single})
            self.assertIn('expected one complete', self.ask(port, '--callers', STRICT).stderr)
        self.assertEqual(self.totals()['calls'], 5)

    def test_trace_limit_prevents_publication(self):
        self.commit(**{f'wrap{i}.py': f'from base import scale\ndef alias{i}(x):\n    return scale(x)\n'
                       for i in range(33)})
        trace = json.loads(subprocess.check_output(self.cli + ['locate', 'scale', '--repo', self.root, '--callers']))
        self.assertTrue(trace['caller_trace']['truncated'])
        with model_server([]) as port:
            self.assertIn('expected one complete', self.ask(port, '--callers', STRICT).stderr)
        self.assertEqual(self.totals()['calls'], 0)
