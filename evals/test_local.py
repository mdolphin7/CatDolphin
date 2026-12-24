import unittest

from evals.local import check_edit, source_lines


class EditScoring(unittest.TestCase):
    def test_replacement_must_be_bounded_complete_lines(self):
        result = dict(evidence=[dict(line=1, excerpt='37')], verification='json_syntax')
        for value in [{'42': None}, '42', [42], ['42\n'], ['42'] + [''] * 8]:
            self.assertFalse(check_edit('37', dict(result, replacement=value), '42', True))

    def test_duplicate_keys_do_not_pass_by_last_value(self):
        source = '{"debug":true}'
        expected = '{"debug":false}'
        result = dict(evidence=[dict(line=1, excerpt=source)], verification='json_syntax',
                      replacement=['{"debug":true,"debug":false}'])
        self.assertFalse(check_edit(source, result, expected, True))
        result['replacement'] = [expected]
        self.assertTrue(check_edit(source, result, expected, True))

    def test_exact_numbers_exclude_booleans(self):
        for candidate, expected, valid in [
            ('4.2e1', '42', True), ('42.0', '42', True), ('true', '1', False),
            ('42.000000000000001', '42', False), ('NaN', '42', False),
            ('{"x":1}', '{"x":true}', False), ('"42"', '42', False),
        ]:
            with self.subTest(candidate=candidate):
                result = dict(evidence=[dict(line=1, excerpt='0')], verification='json_syntax',
                              replacement=[candidate])
                self.assertEqual(check_edit('0', result, expected, True), valid)

    def test_source_boundaries_match_rust_lines(self):
        self.assertEqual(source_lines(''), [])
        self.assertEqual(source_lines('a\r\n\nb\n'), ['a', '', 'b'])
        self.assertEqual(source_lines('a\rb\u2028c\r'), ['a\rb\u2028c\r'])
        self.assertEqual(source_lines('a\r\r\n'), ['a\r'])
