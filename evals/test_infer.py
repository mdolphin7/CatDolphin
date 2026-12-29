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
JS = '--infer-focus=js'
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

    def test_js_opt_in_matches_explicit_focus_without_disclosing_headers(self):
        (self.repo/'view.tsx').write_text('  export default async function invoiceTotal<T>(x: T) {\n    return x;\n}\n')
        (self.repo/'noise.ts').write_text(''.join(
            f'export function noiseItem{i}(input: number, count: number, limit: number = 7) {{ return count; }}\n'
            for i in range(600)))
        (self.repo/'.ignored.js').write_text('function invoiceTotal(x) {return 0;}')
        base = self.commit()
        (self.repo/'view.tsx').write_text('DIRTY')
        (self.repo/'extra.js').write_text('function invoiceTotal(x) {}')
        requests = []
        with model_server([READ, ANSWER] * 2, requests=requests) as port:
            question = 'Invoice total 是如何计算的？'
            self.assertNotEqual(self.ask(port, INFER, question=question).returncode, 0)
            inferred = self.ask(port, JS, question=question)
            explicit = self.ask(port, '--focus', 'invoiceTotal', question=question)
        self.assertEqual(inferred.returncode, 0, inferred.stderr)
        report = json.loads(inferred.stdout)
        self.assertEqual((report['base'], report['inferred_focus']), (base, 'invoiceTotal'))
        self.assertEqual(report['retrieved'], json.loads(explicit.stdout)['retrieved'])
        self.assertEqual(len(requests), 4)
        self.assertEqual(requests[:2], requests[2:])
        for marker in ('noiseItem', 'DIRTY', 'extra.js', '.ignored.js', 'parcel_weight'):
            self.assertNotIn(marker, inferred.stdout + json.dumps(requests))

    def test_js_ambiguity_and_budget_block_inference(self):
        (self.repo/'core.js').write_text('function invoiceTotal(x) {return x;}\n')
        requests = []
        with model_server([], requests=requests) as port:
            for other in ['function* invoiceTotal(x) {yield x;}', 'async function *invoiceTotal(x) {}',
                          'export default async function * invoiceTotal(x) {}', 'function*invoiceTotal() {}',
                          'export async function invoiceTotal (x) {}', '  function invoiceTotal<T>(x:T) {}',
                          'export const invoiceTotal = x => 0', 'function totalInvoice(x) {}',
                          'export function noiseItem(x) {}\n' * 1800]:
                (self.repo/'other.ts').write_text(other)
                self.commit()
                out = self.ask(port, JS, question='Where is invoice total?')
                self.assertIn('supply --focus', out.stderr)
                self.assertFalse(out.stdout)
            (self.repo/'other.ts').unlink()
            (self.repo/'other.py').write_text('def invoice_total(x): pass\n')
            self.commit()
            self.assertIn('supply --focus', self.ask(port, JS, question='Invoice total?').stderr)
            self.assertIn('requires Python', self.ask(port, JS, '--callers').stderr)
            self.assertEqual(self.ask(port, JS, '--focus', 'invoiceTotal').returncode, 2)
        self.assertFalse(requests)

    def test_whole_identifier_distinguishes_context_and_hides_distant_substrings(self):
        (self.repo/'cost.py').write_bytes(
            b'inactive_seats\r\nactive_seats2\r\n$active_seats\r\nactive_seats\r\n'
            b'active_seats_old\r\ninactive_seats + obj.active_seats(x)\r\nactive_seats$\r\n')
        (self.repo/'noise.py').write_text('inactive_seats = 300\n')
        (self.repo/'.hidden.py').write_text('active_seats = 400\n')
        base = self.commit()
        (self.repo/'cost.py').write_text('DIRTY')
        (self.repo/'untracked.py').write_text('active_seats = 500')
        requests = []
        with model_server([READ, dict(ANSWER, lines=[4])] * 2, requests=requests) as port:
            ordinary = self.ask(port, question='What is active_seats?')
            out = self.ask(port, '--whole-identifier', question='What is active_seats?')
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn('noise.py', ordinary.stdout)
        data = json.loads(out.stdout)
        self.assertEqual(data['base'], base)
        self.assertEqual([r['matched'] for r in data['retrieved']], [False, False, False, True, False, True, False])
        self.assertEqual([r['line'] for r in data['retrieved'] if r['cited']], [4])
        for marker in ['noise.py', '.hidden.py', 'DIRTY', 'untracked.py']:
            self.assertNotIn(marker, out.stdout + json.dumps(requests[2:]))

    def test_whole_identifier_git_boundaries_and_inference(self):
        (self.repo/'other.ts').write_text('$itemPrice itemPrice$raw éitemPrice itemPrice中\n')
        (self.repo/'app.js').write_text('function itemPrice(x) {return x;}')
        self.commit()
        with model_server([READ, dict(ANSWER, lines=[1])] * 2) as port:
            inferred = self.ask(port, JS, '--whole-identifier', question='Item price?')
            explicit = self.ask(port, '--focus', 'itemPrice', '--whole-identifier', question='Item price?')
        self.assertEqual(inferred.returncode, 0, inferred.stderr)
        rows = json.loads(inferred.stdout)['retrieved']
        self.assertEqual(rows, json.loads(explicit.stdout)['retrieved'])
        self.assertEqual({r['path'] for r in rows}, {'app.js'})
        self.assertTrue(all(r['matched'] for r in rows))

    def test_whole_identifier_rejects_invalid_terms_and_conflicting_modes(self):
        base = self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            for term in ['weight', 'parcel', 'parcel.*', 'a|b', '9x', 'π', 'x' * 257, 'a b', '$name', '--help']:
                out = self.ask(port, '--whole-identifier', '--focus=' + term)
                self.assertNotEqual(out.returncode, 0)
                self.assertFalse(out.stdout)
            for flags in [('--callers',), ('--require-chain-citations',), ('--expect-head', base),
                          ('--callers', '--require-chain-citations'),
                          ('--changes-since', base, '--expect-head', base)]:
                self.assertEqual(self.ask(port, '--whole-identifier', *flags).returncode, 2)
        self.assertFalse(requests)

    def test_conflicting_lookup_cannot_silently_drop_revision_guard(self):
        base = self.commit()
        (self.repo/'cost.py').write_text('def parcel_weight(x):\n    return x // 7\n')
        self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            for flags in [(INFER,), ('--focus', 'parcel_weight'), (INFER, '--whole-identifier')]:
                out = self.ask(port, '--expect-head', base, *flags)
                self.assertNotEqual(out.returncode, 0)
                self.assertIn('--expect-head', out.stderr)
                self.assertFalse(out.stdout)
        self.assertFalse(requests)

    def locate(self, term, *flags):
        return subprocess.run(self.cli + ['locate', term, '--repo', self.repo, *flags],
                              text=True, capture_output=True, timeout=15)

    def test_preview_matches_pinned_lookup_without_opening_a_ledger(self):
        (self.repo/'old.py').write_text('old_parcel_weight = 100\n')
        (self.repo/'fee.py').write_text('from cost import parcel_weight\ndef price(x):\n    return parcel_weight(x)\n')
        (self.repo/'test_fee.py').write_text('from fee import price\nassert price(11) == 2\n')
        (self.repo/'app.ts').write_text('export function invoiceTotal(x: number) {\n return x;\n}\n')
        base = self.commit()
        (self.repo/'cost.py').write_text('DIRTY')
        (self.repo/'ignored.ts').write_text('function invoiceTotal() {}')
        cases = [('parcel_weight', ['--whole-identifier']), (QUESTION, [INFER, '--whole-identifier']),
                 (QUESTION, [INFER, '--callers']), ('Invoice total?', [JS, '--whole-identifier'])]
        previews = []
        for term, flags in cases:
            out = self.locate(term, *flags)
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertNotIn('DIRTY', out.stdout)
            preview = json.loads(out.stdout)
            self.assertEqual(preview['base'], base)
            self.assertNotIn('run_id', preview)
            self.assertFalse(any(r['cited'] for r in preview['retrieved']))
            self.assertEqual(preview, json.loads(self.locate(term, *flags, '--lookup-head', base).stdout))
            previews.append(preview)
        self.assertFalse(Path(self.cli[-1]).exists())
        with model_server([READ, ANSWER] * len(cases)) as port:
            for (term, flags), preview in zip(cases, previews):
                out = self.ask(port, *flags, '--lookup-head', base, question=term)
                self.assertEqual(out.returncode, 0, out.stderr)
                data = json.loads(out.stdout)
                for key in ('run_id', 'steps', 'text', 'unreported_calls'):
                    del data[key]
                for row in data['retrieved']:
                    row['cited'] = False
                self.assertEqual(preview, data)

    def test_stale_pin_fails_before_discovery_or_inference(self):
        base = self.commit()
        (self.repo/'cost.py').write_text('moved = True\n')
        current = self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            for pin in [base, current[:12], 'HEAD', current + '^', '']:
                flags = [INFER, '--lookup-head', pin]
                for out in [self.locate(QUESTION, *flags), self.ask(port, *flags)]:
                    self.assertNotEqual(out.returncode, 0)
                    self.assertFalse(out.stdout)
                    self.assertIn('HEAD differs', out.stderr)
            for extra in [('--changes-since', base, '--expect-head', current), ('--expect-head', current)]:
                self.assertEqual(self.ask(port, '--lookup-head', current, *extra).returncode, 2)
        self.assertFalse(requests)
        self.assertEqual(json.loads(subprocess.check_output(self.cli + ['events'], timeout=5)), [])

    def test_pin_rechecked_before_next_request_and_publication(self):
        base = self.commit()
        for step in (1, 2):
            def replies():
                for i, action in enumerate([READ, ANSWER], 1):
                    if i == step:
                        (self.repo/'marker').write_text(str(step))
                        self.commit()
                    yield action

            requests = []
            with model_server(replies(), requests=requests) as port:
                out = self.ask(port, INFER, '--lookup-head', base)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
            self.assertIn('HEAD changed', out.stderr)
            self.assertEqual(len(requests), step)
            base = git(self.repo, 'rev-parse', 'HEAD')
        events = json.loads(subprocess.check_output(self.cli + ['events'], timeout=5))
        self.assertEqual([e['outcome'] for e in events if e['kind'] == 'finished'], ['failed', 'failed'])
        self.assertEqual(sum(e['kind'] == 'usage' for e in events), 3)

    def test_incompatible_modes_cannot_drop_lookup_constraints(self):
        base = self.commit()
        file = ['--file', self.repo/'cost.py']
        change = ['--repo', self.repo, '--changes-since', base, '--expect-head', base]
        for flags in [file, change]:
            for constraint in [['--lookup-head', base], ['--also-focus', 'second'], ['--require-chain-citations'],
                               [INFER], ['--whole-identifier'], ['--callers'], ['--focus', 'parcel_weight']]:
                out = subprocess.run(self.cli + ['ask', QUESTION, '--model', 'fixture', *flags, *constraint],
                                     capture_output=True, timeout=5)
                self.assertEqual(out.returncode, 2, (flags, constraint))
        for flags in [[JS, '--callers'], [INFER, '--whole-identifier', '--callers']]:
            self.assertNotEqual(self.locate(QUESTION, *flags).returncode, 0)
        self.assertFalse(Path(self.cli[-1]).exists())

    def test_joint_lookup_matches_preview_and_charges_withheld_answers(self):
        (self.repo/'app.ts').write_text('export function itemPrice() {\n  return 20;\n}\n')
        (self.repo/'noise.py').write_text('old_parcel_weight = 77\nitemPriceOld = 8\n')
        base = self.commit()
        (self.repo/'app.ts').write_text('DIRTY')
        flags = ['--also-focus', 'itemPrice', '--lookup-head', base]
        preview = json.loads(self.locate('parcel_weight', *flags).stdout)
        self.assertFalse(Path(self.cli[-1]).exists())
        self.assertEqual(preview['comparison'], [{'identifier': 'parcel_weight', 'evidence': [4, 5]},
                                                 {'identifier': 'itemPrice', 'evidence': [1, 2]}])
        self.assertEqual([row['matched'] for row in preview['retrieved']], [True, False, False, True, False])
        actions = []
        for lines in [[2], [5, 5], [3, 5], [5, 2]]:
            actions.extend([READ, dict(ANSWER, lines=lines)])
        requests = []
        with model_server(actions, requests=requests) as port:
            for _ in range(3):
                out = self.ask(port, '--focus', 'parcel_weight', *flags)
                self.assertNotEqual(out.returncode, 0)
                self.assertFalse(out.stdout)
                self.assertIn('cite a complete observed line', out.stderr)
            out = self.ask(port, '--focus', 'parcel_weight', *flags)
        self.assertEqual(out.returncode, 0, out.stderr)
        answer = json.loads(out.stdout)
        self.assertEqual(answer['comparison'], preview['comparison'])
        self.assertEqual([dict(row, cited=False) for row in answer['retrieved']], preview['retrieved'])
        self.assertEqual([r['line'] for r in answer['retrieved'] if r['cited']], [2, 2])
        self.assertEqual(len(requests), 8)
        for marker in ['DIRTY', 'noise.py', 'itemPriceOld', str(self.repo)]:
            self.assertNotIn(marker, out.stdout + json.dumps(requests))
        totals = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['totals']
        self.assertEqual((totals['calls'], totals['input'], totals['output']), (8, 56, 24))

    def test_joint_lookup_deduplicates_shared_context_and_requires_distinct_observations(self):
        (self.repo/'cost.py').write_text('limit_a = 7\nlimit_b = 9\ncheck(limit_a, limit_b)\n')
        self.commit()
        flags = ['--also-focus', 'limit_b', '--whole-identifier']
        preview = json.loads(self.locate('limit_a', *flags).stdout)
        self.assertEqual(len(preview['retrieved']), 3)
        self.assertEqual([side['evidence'] for side in preview['comparison']], [[1], [2]])
        with model_server([READ, dict(ANSWER, lines=[1, 3]), dict(ANSWER, lines=[1, 2]),
                           READ, dict(ANSWER, lines=[1, 2])]) as port:
            args = ['--focus', 'limit_a', *flags]
            self.assertIn('cite a complete observed line', self.ask(port, *args).stderr)
            self.assertIn('not observed', self.ask(port, *args).stderr)
            self.assertEqual(self.ask(port, *args).returncode, 0)

    def test_joint_lookup_rejects_invalid_or_missing_sides_before_inference(self):
        (self.repo/'cost.py').write_text('limit_a = 1\ncompare(limit_a, limit_b)\nlimit_b_old = 3\n')
        base = self.commit()
        requests = []
        with model_server([], requests=requests) as port:
            for second in ['limit_a', 'limit_b', 'absent', 'a.*', 'x' * 257, '9invalid', 'é']:
                flags = ['--also-focus', second]
                for out in [self.locate('limit_a', *flags), self.ask(port, '--focus', 'limit_a', *flags)]:
                    self.assertNotEqual(out.returncode, 0)
                    self.assertFalse(out.stdout)
            for extra in [[], [INFER], ['--callers'], ['--require-chain-citations'],
                          ['--changes-since', base, '--expect-head', base]]:
                out = self.ask(port, '--also-focus', 'limit_b', *extra, question='Compare limit_a')
                self.assertNotEqual(out.returncode, 0)
        self.assertFalse(requests)

    def test_joint_lookup_checks_head_before_publication_and_accounts_for_missing_usage(self):
        base = self.commit()
        args = ['--focus', 'parcel_weight', '--also-focus', 'parcel_width', '--lookup-head', base]

        def replies():
            yield READ
            (self.repo/'marker').write_text('new')
            self.commit()
            yield dict(ANSWER, lines=[2, 4])

        with model_server(replies(), report_usage=False) as port:
            out = self.ask(port, *args)
            self.assertIn('HEAD changed', out.stderr)
            self.assertFalse(out.stdout)
            self.assertIn('HEAD differs', self.ask(port, *args).stderr)
        totals = json.loads(subprocess.check_output(self.cli + ['status'], timeout=5))['totals']
        self.assertEqual(totals['unreported_calls'], 2)

    def test_joint_explicit_js_identifiers_allow_underscores(self):
        (self.repo/'app.js').write_text('export function item_price() {\n  return 20;\n}\n'
                                        'function _itemPrice() {\n  return 25;\n}\n')
        self.commit()
        flags = ['--also-focus', '_itemPrice']
        preview = json.loads(self.locate('item_price', *flags).stdout)
        self.assertEqual([s['evidence'] for s in preview['comparison']], [[1, 2], [4, 5]])
        with model_server([READ, dict(ANSWER, lines=[2, 5])]) as port:
            out = self.ask(port, '--focus', 'item_price', *flags)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual([r['line'] for r in json.loads(out.stdout)['retrieved'] if r['cited']], [2, 5])

    def test_integer_order_follows_terminal_order_without_a_model_or_ledger(self):
        (self.repo/'cost.py').write_bytes(b'def retention_days():\r\n    return 14\r\n')
        (self.repo/'app.ts').write_text('export async function replayDelay() {\n  return 20;\n}\n')
        base = self.commit()
        (self.repo/'cost.py').write_text('DIRTY')
        (self.repo/'extra.py').write_text('def retention_days():\n    return 200\n')
        left = dict(identifier='retention_days', value=14, evidence=5)
        right = dict(identifier='replayDelay', value=20, evidence=2)
        for a, b, order in [(left, right, 'lt'), (right, left, 'gt')]:
            args = [a['identifier'], '--also-focus', b['identifier'], '--lookup-head', base]
            preview = json.loads(self.locate(*args).stdout)
            out = self.locate(*args, '--compare-integers')
            self.assertEqual(out.returncode, 0, out.stderr)
            report = json.loads(out.stdout)
            self.assertEqual(report.pop('integer_comparison'), dict(operands=[a, b], order=order))
            self.assertEqual(report, preview)
            for operand in (a, b):
                row = report['retrieved'][operand['evidence'] - 1]
                self.assertEqual(row['excerpt'].strip().rstrip(';'), f"return {operand['value']}")
                self.assertFalse(row['cited'])
        (self.repo/'cost.py').write_text('def retention_days():\n    return 20\n')
        self.commit()
        self.assertIn('HEAD differs', self.locate(*args, '--compare-integers').stderr)
        self.assertNotEqual(self.locate(*args[:-2], '--compare-integers').returncode, 0)
        (self.repo/'extra.py').unlink()
        self.commit()
        out = self.locate(*args[:-2], '--compare-integers')
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(json.loads(out.stdout)['integer_comparison']['order'], 'eq')
        self.assertFalse(Path(self.cli[-1]).exists())

    def test_integer_check_rejects_ambiguous_or_partial_source(self):
        getter = 'def retention_days():\n    return 14\n'
        (self.repo/'app.js').write_text('export function replayDelay() {\n  return 20;\n}\n')
        args = ['retention_days', '--also-focus', 'replayDelay', '--compare-integers']
        for source in ['"""\n' + getter + '"""\n', '@wrapper\n' + getter, '# gap\n' * 8 + getter,
                       getter + '\n' * 8 + 'ｒｅｔｅｎｔｉｏｎ_days = other\n', getter * 2,
                       getter + '\n' * 8 + 'x' * 1024, getter.replace('14', '14 * 2'),
                       getter.replace('14', '9007199254740992')]:
            (self.repo/'cost.py').write_text(source)
            self.commit()
            out = self.locate(*args)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
        for flags in [[], [INFER], ['--callers']]:
            self.assertEqual(self.locate('retention_days', '--compare-integers', *flags).returncode, 2)
        self.assertEqual(self.ask(1, '--focus', *args).returncode, 2)
        self.assertFalse(Path(self.cli[-1]).exists())

    def test_integer_check_rejects_reserved_getter_names(self):
        (self.repo/'cost.py').write_text('def threshold():\n    return 14\n')
        for ext, names in [('py', ['class', '__debug__', '__peg_parser__', 'False', 'async']),
                           ('js', ['class', 'await', 'eval', 'arguments']),
                           ('ts', ['enum', 'yield', 'interface', 'let'])]:
            path = self.repo/f'other.{ext}'
            for name in names:
                with self.subTest(ext=ext, name=name):
                    path.write_text(f'def {name}():\n    return 20\n' if ext == 'py' else
                                    f'export function {name}() {{\n  return 20;\n}}\n')
                    self.commit()
                    out = self.locate('threshold', '--also-focus', name, '--compare-integers')
                    self.assertNotEqual(out.returncode, 0)
                    self.assertFalse(out.stdout)
            path.unlink()
        self.assertFalse(Path(self.cli[-1]).exists())

    def test_constant_comparisons_bind_pinned_lines_in_operator_order(self):
        (self.repo/'cost.py').write_bytes(b'KEEP_DAYS = 14\r\n\r\nPOOL = 16\r\n')
        (self.repo/'web.ts').write_text('export const count = 16;\nexport const delayDays = 20;\n')
        base = self.commit()
        (self.repo/'web.ts').write_text('DIRTY')
        (self.repo/'extra.py').write_text('KEEP_DAYS = 100')
        for left, right, order, values, lines in [
                ('KEEP_DAYS', 'delayDays', 'lt', [14, 20], [1, 2]),
                ('count', 'POOL', 'eq', [16, 16], [1, 3]),
                ('POOL', 'KEEP_DAYS', 'gt', [16, 14], [3, 1]),
                ('delayDays', 'count', 'gt', [20, 16], [2, 1])]:
            args = [left, '--also-focus', right, '--lookup-head', base]
            preview = json.loads(self.locate(*args).stdout)
            self.assertFalse(self.locate(*args, '--compare-integers').stdout)
            out = self.locate(*args, '--compare-integers=constants')
            self.assertEqual(out.returncode, 0, out.stderr)
            report = json.loads(out.stdout)
            comparison = report.pop('integer_comparison')
            self.assertEqual(report, preview)
            self.assertEqual(comparison['order'], order)
            operands = comparison['operands']
            self.assertEqual([o['identifier'] for o in operands], [left, right])
            self.assertEqual([o['value'] for o in operands], values)
            self.assertEqual([report['retrieved'][o['evidence'] - 1]['line'] for o in operands], lines)
        self.commit()
        self.assertIn('HEAD differs', self.locate(*args, '--compare-integers=constants').stderr)
        self.assertFalse(Path(self.cli[-1]).exists())

    def test_constant_module_rejects_unseen_suffixes_and_duplicate_bindings(self):
        args = ['LOW', '--also-focus', 'HIGH', '--compare-integers=constants']
        prefix = 'LOW = 0\nHIGH = 5\nOTHER = 6\n' + '\n' * 10
        for suffix in ['OTHER = 7', 'BAD = 1 + 2', 'UNSAFE = 9007199254740992', '# note',
                       'Ａ = 5', '"""', '\n' * (1025 - len(prefix))]:
            (self.repo/'cost.py').write_text(prefix + suffix)
            self.commit()
            self.assertEqual(self.locate(*args[:-1]).returncode, 0)
            out = self.locate(*args)
            self.assertNotEqual(out.returncode, 0)
            self.assertFalse(out.stdout)
        (self.repo/'cost.py').write_text(prefix.ljust(1024, '\n'))
        self.commit()
        self.assertEqual(self.locate(*args).returncode, 0)
        self.assertEqual(self.locate('LOW', args[-1]).returncode, 2)
        self.assertEqual(self.ask(1, '--focus', *args).returncode, 2)
        self.assertFalse(Path(self.cli[-1]).exists())
