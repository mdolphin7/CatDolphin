import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from evals import handoff, retry
from evals.fixture import model_server


def task(*steps, output=10):
    return dict(elapsed_ms=50, attempt_outcomes=list(steps),
                calls=[dict(input=20, output=output, cached=5) for _ in steps])


class HandoffTest(unittest.TestCase):
    def test_no_switch_on_other_or_noninitial_failures(self):
        for prefix in [('repeated', 'unchanged'), ('unchanged', 'invalid_edit'),
                       ('visible_failed', 'unchanged', 'unchanged')]:
            sim = handoff.simulate({'a': task(*prefix, 'verified')}, {'a': task('verified')})
            self.assertEqual(sim['passed'], ['a'])
            self.assertFalse(sim['switched'])
            self.assertEqual(sim['calls'], len(prefix)+1)
            self.assertEqual(sim['tokens'], sim['calls']*30)

    def test_changed_request_cap_and_uncertain_deadline_block_projection(self):
        a = task('unchanged', 'unchanged', 'verified', output=256)
        b = task('invalid_edit', 'verified')
        self.assertIsNone(handoff.simulate({'a': a}, {'a': b}))
        a['calls'][1]['output'] = 246
        self.assertEqual(handoff.simulate({'a': a}, {'a': b})['calls'], 4)
        b['elapsed_ms'] = 44950
        self.assertIsNone(handoff.simulate({'a': a}, {'a': b}))
        with self.assertRaises(ValueError):
            handoff.simulate({'a': a}, {'b': b})

    def test_identity_and_accounting_are_bound_to_each_control(self):
        trace = {'a': dict(run_id=2, attempt_outcomes=['verified'], usage=dict(input=8, output=2, cached=3))}
        event = dict(kind='usage', model='one', run_id=2, call_id='1', input=8, output=2, cached=3)
        for change in [dict(kind='usage_missing'), dict(model='two'), dict(call_id='2'),
                       dict(run_id=1), dict(output=513), dict(input=7), dict(cached=9)]:
            with self.assertRaises(ValueError):
                handoff.attach_usage(trace, [dict(event, **change)], 'one')
        for events in [[], [event, event]]:
            with self.assertRaises(ValueError):
                handoff.attach_usage(trace, events, 'one')
        for endpoint in [('one', 2), ('', 1), ('two', 0), ('two', 65536)]:
            with self.assertRaises(ValueError):
                handoff.run(None, ('one', 1), endpoint)

    def test_handoff_must_preserve_each_control_success(self):
        controls = {'primary': dict(complete=True, passed=['a'], tokens=150),
                    'secondary': dict(complete=True, passed=['b'], tokens=150)}
        failed = task(*(['invalid_edit']*4))
        traces = {'primary': {'a': task('verified'), 'b': task(*(['unchanged']*4))},
                  'secondary': {'a': failed, 'b': task('verified')}}
        self.assertEqual(handoff.compare(controls, traces)['decision'], 'more_verified')
        traces['secondary']['b']['elapsed_ms'] = 45000
        self.assertEqual(handoff.compare(controls, traces)['decision'], 'budget_uncertain')
        traces['primary']['b'] = failed
        result = handoff.compare(controls, traces)
        self.assertEqual(result['decision'], 'regression')
        self.assertEqual(result['lost'], {'primary': [], 'secondary': ['b']})

    def test_no_projection_on_missing_usage(self):
        controls = {role: dict(tokens=20, complete=role == 'primary') for role in ['primary', 'secondary']}
        result = handoff.compare(controls, {})
        self.assertEqual(result['decision'], 'incomplete')
        self.assertIsNone(result['simulated'])
        self.assertEqual(result['actual_reported_tokens'], 40)

    @unittest.skipUnless(os.getenv('CATD_REPAIR_BINARY'), 'requires CLI and sandbox')
    def test_three_arms_preserve_late_regression_and_real_model_usage(self):
        def edit(line, expr):
            return dict(line=line, replacement='return ' + expr)

        # First control recovers on call four. Secondary needs three, but has only two left.
        a = edit(3, '(x + DAYS - 1) // DAYS')
        b = edit(8, '2*x if 2*x < CEILING else CEILING')
        c = edit(3, 'x - FREE if x > FREE else 0')
        d = edit(8, '(x + BLOCK - 1) // BLOCK')
        primary = [edit(3, 'x // DAYS')]*3 + [a, b] + [edit(3, 'x + FREE')]*4 + [d]
        secondary = [{}, {}, a, b, c, d]
        left, right = [], []
        with tempfile.TemporaryDirectory() as tmp, patch.object(retry, 'CLI', os.environ['CATD_REPAIR_BINARY']), \
                patch.object(handoff, 'DEVELOPMENT', handoff.DEVELOPMENT[:2]), \
                patch.object(handoff, 'HELD_OUT', handoff.HELD_OUT[:2]), \
                model_server(primary, requests=left) as p, model_server(secondary, requests=right) as s:
            report = handoff.run(Path(tmp).resolve(), ('one', p), ('two', s))
        self.assertEqual((len(left), len(right)), (10, 6))
        self.assertTrue(all(r['model'] == 'one' for r in left))
        self.assertTrue(all(r['model'] == 'two' for r in right))
        self.assertEqual((report['actual_calls'], report['actual_reported_tokens']), (16, 160))
        dev, held = report['groups'].values()
        self.assertEqual(dev['decision'], 'regression')
        self.assertEqual(dev['lost']['primary'], ['started_weeks'])
        self.assertEqual(dev['lost']['secondary'], ['started_weeks'])
        self.assertEqual(held['decision'], 'no_gain')
        sim = held['simulated']
        self.assertEqual(sim['passed'], ['extra_requests', 'work_blocks'])
        self.assertEqual(sim['switched'], ['extra_requests'])
        self.assertEqual(sim['usage']['primary']['calls'], 3)
        self.assertEqual(sim['usage']['secondary']['calls'], 1)
        self.assertEqual(sim['tokens'], 40)
        for marker in ['independent/', 'chain.', 'test_invisible']:
            self.assertNotIn(marker, json.dumps([left, right, report]))
        for marker in ['patch', '.py', 'return ', 'messages']:
            self.assertNotIn(marker, json.dumps(report))
