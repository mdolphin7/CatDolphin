import unittest

from evals.local import check_edit


class EditScoring(unittest.TestCase):
    def test_duplicate_keys_do_not_pass_by_last_value(self):
        source = '{"debug":true}'
        expected = '{"debug":false}'
        result = dict(evidence=[dict(line=1, excerpt=source)], verification='json_syntax',
                      replacement=['{"debug":true,"debug":false}'])
        self.assertFalse(check_edit(source, result, expected, True))
        result['replacement'] = [expected]
        self.assertTrue(check_edit(source, result, expected, True))
