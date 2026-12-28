import http.client
import json
import tempfile
import threading
import unittest
from time import monotonic

import watch


def frame(calls=1, state='running'):
    empty = dict.fromkeys(watch.COUNTERS, 0)
    usage = dict(empty, calls=calls, input=30*calls, cached=12*calls, output=4*calls, unpriced_calls=calls)
    runs = [dict(id=1, label='repair_batch', state=state, parent=None, usage=empty),
            dict(id=2, label='repair', state=state, parent=1, usage=usage)]
    if state == 'succeeded':
        runs.append(dict(runs[1], id=3))
    totals = {k: sum(r['usage'][k] for r in runs) for k in empty}
    ledger = dict(runs=runs, active=2 if state == 'running' else 0, active_children=int(state == 'running'),
                  totals=totals, runs_without_usage=1 if calls else len(runs))
    return dict(ledger=ledger, project_reviews=[], more_reviews=False)


class WatchTest(unittest.TestCase):
    def setUp(self):
        self.server = watch.serve()
        self.addCleanup(self.server.server_close)

    def feed(self, data):
        with tempfile.TemporaryFile() as stream:
            stream.write(data)
            stream.seek(0)
            watch.consume(self.server, stream.fileno(), monotonic()+3)
        return self.server.snapshot[:2]

    def test_only_bounded_terminal_counts_are_accepted(self):
        for count in [1, 9, True, '2', 2.0]:
            with self.assertRaises(ValueError):
                watch.serve(count)
        for count in [2, 8]:
            with watch.serve(count) as server:
                self.assertEqual(server.planned, count)
        data = frame()
        data['planned'] = 2
        self.assertNotIn('planned', watch.sanitize(data, []))

    def test_rejects_unrelated_or_regressing_runs(self):
        previous = watch.sanitize(frame(), [])['ledger']['runs']
        for mutate in [lambda f: f['project_reviews'].append('private'),
                       lambda f: f['ledger']['runs'][1].update(label='private'),
                       lambda f: f['ledger']['runs'][1].update(id=3),
                       lambda f: f['ledger']['runs'][1].update(parent=True),
                       lambda f: f['ledger']['runs'][0].update(state='succeeded'),
                       lambda f: f['ledger']['runs'][1]['usage'].update(cached=500),
                       lambda f: f['ledger']['totals'].update(input=0),
                       lambda f: f['ledger'].update(active_children=True)]:
            data = frame()
            mutate(data)
            with self.assertRaises(ValueError):
                watch.sanitize(data, previous)
        for data in [frame(0), frame(5), frame(0, 'succeeded')]:
            with self.assertRaises(ValueError):
                watch.sanitize(data, previous)
        finished = watch.sanitize(frame(1, 'succeeded'), previous)
        with self.assertRaises(ValueError):
            watch.sanitize(frame(2, 'succeeded'), finished['ledger']['runs'])

    def test_eof_bounds_and_invalid_lines_never_signal_completion(self):
        line = json.dumps(frame()).encode() + b'\n'
        final = json.dumps(frame(2, 'succeeded')).encode() + b'\n'
        self.assertEqual(self.feed(line + final*59)[0], 'finished')
        self.assertEqual(self.feed(final + line)[0], 'invalid')
        self.assertEqual(self.feed(line)[0], 'ended')
        self.assertEqual(self.feed(line*60 + final)[0], 'ended')
        for malformed in [line[:-1], b'\xff\n', b'null\n', b'{"ledger":1,"ledger":2}\n',
                          b' ' * (watch.MAX_LINE+1) + final]:
            state, last = self.feed(line + malformed)
            self.assertEqual(state, 'invalid')
            self.assertEqual(last['ledger']['totals']['input'], 30)

    def test_only_cached_allowlisted_data_is_readable(self):
        worker = threading.Thread(target=self.server.serve_forever, args=(0.02,))
        worker.start()
        self.addCleanup(worker.join, 3)
        self.addCleanup(self.server.shutdown)

        def get(path, status=200, method='GET', **headers):
            conn = http.client.HTTPConnection(self.server.host, timeout=4)
            try:
                conn.request(method, path, headers=headers)
                response = conn.getresponse()
                self.assertEqual(response.status, status)
                self.assertEqual(response.getheader('Cache-Control'), 'no-store')
                return response.read()
            finally:
                conn.close()

        header = {'X-CatDolphin-Watch': self.server.session}
        page = get('/')
        self.assertIn(self.server.session.encode(), page)
        self.assertNotIn(b'data-planned', page)
        self.assertIn(b"connect-src 'self'", page)
        self.assertEqual(json.loads(get('/frame', **header))['state'], 'waiting')
        for path in ['/frame?path=anything', '/runs', '/repair-demo', '/workbench/app.py', '/anything']:
            self.assertFalse(get(path, 403, **header))
        self.assertFalse(get('/frame', 403))
        self.assertFalse(get('/frame', 403, **{'X-CatDolphin-Watch': 'expired'}))
        self.assertFalse(get('/frame', 403, Host='invalid', **header))
        self.assertFalse(get('/frame', 405, method='POST', **header))
        data = frame()
        data['ledger']['runs'][1].update(patch='private', path='private')
        data['ledger']['runs'][1]['usage']['prompt'] = 'private'
        data['ledger']['totals']['source'] = 'private'
        self.server.snapshot = ('live', watch.sanitize(data, []), monotonic()-6)
        raw = get('/frame', **header)
        self.assertNotIn(b'private', raw)
        self.assertEqual(json.loads(raw)['state'], 'stale')
        self.feed(json.dumps(frame(1, 'cancelled')).encode() + b'\n')
        last = json.loads(get('/frame', **header))
        self.assertEqual(last['state'], 'finished')
        self.assertEqual(last['frame']['ledger']['runs'][0]['state'], 'cancelled')
