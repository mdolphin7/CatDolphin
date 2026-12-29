"""Read-only checks against synthetic committed settings."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from evals.project import git


@unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI')
class ConstantRules(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name).resolve()/'repo'
        self.repo.mkdir()
        git(self.repo, 'init', '--template=', '-q')
        self.db = self.repo.parent/'ledger'
        (self.repo/'service.py').write_text('LIMIT = 32\nPOOL = 4\nPRIVATE = 778812\n')
        (self.repo/'client.ts').write_text('export const count = 4;\nexport const payload = 60;\n')
        self.base = self.commit()

    def commit(self):
        git(self.repo, 'add', '.')
        git(self.repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'case')
        return git(self.repo, 'rev-parse', 'HEAD')

    def check(self, *rules, base=None, since=None):
        args = [os.environ['CATD_REPAIR_BINARY'], '--db', self.db, 'check-constants',
                '--repo', self.repo, '--lookup-head', self.base if base is None else base]
        if since is not None:
            args.extend(['--since', since])
        for rule in rules:
            args.extend(['--rule', rule])
        out = subprocess.run(args, capture_output=True, text=True, timeout=15)
        self.assertFalse(self.db.exists())
        for marker in ['PRIVATE', '778812', 'DIRTY', str(self.repo), 'export const']:
            self.assertNotIn(marker, out.stdout + out.stderr)
        return out

    def test_order_privacy_and_exit_status(self):
        (self.repo/'service.py').write_text('DIRTY')
        (self.repo/'unknown.py').write_text('POOL = 0\n')
        out = self.check('count:eq:POOL', 'count:le:LIMIT', 'POOL:lt:LIMIT')
        self.assertEqual(out.returncode, 0, out.stderr)
        report = json.loads(out.stdout)
        self.assertTrue(report['passed'])
        self.assertEqual(report['base'], self.base)
        self.assertEqual(set(report['settings']), {'count', 'POOL', 'LIMIT'})
        self.assertEqual(report['settings']['POOL'], dict(path='service.py', line=2, value=4))
        self.assertEqual(report['settings']['count'], dict(path='client.ts', line=1, value=4))
        out = self.check('count:lt:POOL', 'POOL:le:count', 'payload:le:LIMIT', 'MISSING:eq:LIMIT')
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        self.assertFalse(report['passed'])
        self.assertIsNone(report['settings']['MISSING'])
        self.assertEqual([report[k] for k in ['satisfied', 'violated', 'unknown']], [1, 2, 1])
        self.assertEqual([r['status'] for r in report['results']], ['violated', 'satisfied', 'violated', 'unknown'])
        self.assertEqual(report['results'][0]['rule'], dict(left='count', relation='lt', right='POOL'))
        self.assertEqual((self.repo/'service.py').read_text(), 'DIRTY')

    def test_ambiguous_missing_and_invalid_are_unknown(self):
        (self.repo/'copy.py').write_text('LIMIT = 32\n')
        (self.repo/'client.ts').write_text('export const count = 4;\n' + '\n'*10 + 'export const a = 1 + 2;\n')
        (self.repo/'.hidden.py').write_text('POOL = 0\n')
        self.base = self.commit()
        out = self.check('count:eq:POOL', 'LIMIT:eq:POOL')
        self.assertNotEqual(out.returncode, 0)
        report = json.loads(out.stdout)
        self.assertEqual(report['unknown'], 2)
        self.assertIsNone(report['settings']['count'])
        self.assertIsNone(report['settings']['LIMIT'])
        self.assertEqual(report['settings']['POOL']['value'], 4)
        out = self.check('ABSENT:eq:NOT_HERE')
        self.assertNotEqual(out.returncode, 0)
        self.assertEqual(json.loads(out.stdout)['unknown'], 1)

    def test_invalid_inputs_and_limits_do_not_publish(self):
        for rules in [[], ['a:eq:a'], ['a:ge:b'], ['a.*:lt:b'], ['a:lt:9'], ['x:lt:é'], ['a:lt:b:c'],
                      ['a:lt:' + 'b'*257], ['a:lt:b']*2, ['a:eq:b', 'b:eq:a'],
                      [f'a:le:b{i}' for i in range(9)]]:
            out = self.check(*rules)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
        for pin in ['HEAD', self.base[:12], '', '0'*40]:
            out = self.check('count:eq:POOL', base=pin)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
        for text in ['POOL = 4\n' + '\n'*1024, 'POOL = 4\n'*1500]:
            (self.repo/'service.py').write_text(text)
            self.base = self.commit()
            out = self.check('count:eq:POOL')
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)

    def test_transition_report_matches_individual_checks_and_exposes_swapped_failures(self):
        rules = ['payload:le:LIMIT', 'count:eq:POOL', 'count:lt:payload', 'POOL:lt:count']
        before = json.loads(self.check(*rules).stdout)
        (self.repo/'client.ts').write_text('export const payload = 30;\nexport const count = 3;\n')
        tip = self.commit()
        (self.repo/'client.ts').write_text('DIRTY')
        after = json.loads(self.check(*rules, base=tip).stdout)
        self.assertEqual(before['violated'], after['violated'])
        out = self.check(*rules, base=tip, since=self.base)
        self.assertNotEqual(out.returncode, 0)
        data = json.loads(out.stdout)
        self.assertEqual((data['base'], data['head']), (self.base, tip))
        self.assertEqual(data['before'], before['settings'])
        self.assertEqual(data['after'], after['settings'])
        self.assertEqual(data['changed'], ['count', 'payload'])
        self.assertEqual(data['counts'], dict(introduced=1, resolved=1, stable=1, persistent=1, unknown=0))
        self.assertFalse(data['passed'])
        for i, transition in enumerate(['resolved', 'introduced', 'stable', 'persistent']):
            old, new = before['results'][i], after['results'][i]
            self.assertEqual(data['results'][i], dict(rule=old['rule'], before=old['status'],
                                                       after=new['status'], transition=transition))
        self.assertEqual(self.check(rules[0], rules[2], base=tip, since=self.base).returncode, 0)

    def test_unknown_on_either_side_blocks_success(self):
        (self.repo/'other.py').write_text('POOL = 4\n')
        ambiguous = self.commit()
        (self.repo/'other.py').unlink()
        (self.repo/'client.ts').write_text('export const count = 4;\n')
        tip = self.commit()
        for old, new, rule in [(self.base, ambiguous, 'payload:le:POOL'),
                               (ambiguous, tip, 'count:eq:POOL'),
                               (self.base, tip, 'payload:le:LIMIT'),
                               (self.base, tip, 'X:le:Y')]:
            out = self.check(rule, base=new, since=old)
            self.assertNotEqual(out.returncode, 0)
            if new != tip:
                self.assertFalse(out.stdout)
                continue
            data = json.loads(out.stdout)
            self.assertFalse(data['passed'])
            self.assertEqual(data['counts']['unknown'], 1)
            self.assertEqual(data['results'][0]['transition'], 'unknown')
            self.assertEqual(data['changed'], [])

    def test_since_requires_a_distinct_full_commit_not_a_ref_or_tree(self):
        (self.repo/'marker').write_text('second')
        tip = self.commit()
        for invalid in [tip, self.base[:12], self.base.upper(), 'HEAD^', '0'*40, '',
                        git(self.repo, 'rev-parse', 'HEAD^{tree}'), git(self.repo, 'rev-parse', 'HEAD:marker')]:
            out = self.check('count:eq:POOL', base=tip, since=invalid)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)

    def test_both_revisions_share_the_git_output_cap(self):
        (self.repo/'noise.py').write_text('count = 3\n' * 520)
        old = self.commit()
        (self.repo/'marker').write_text('same settings')
        tip = self.commit()
        self.assertEqual(json.loads(self.check('count:eq:POOL', base=tip).stdout)['unknown'], 1)
        out = self.check('count:eq:POOL', base=tip, since=old)
        self.assertNotEqual(out.returncode, 0)
        self.assertFalse(out.stdout)
