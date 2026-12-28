import http.client
import json
import os
import socket
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch
from app import CLI, serve


class WorkbenchTest(unittest.TestCase):
    model = None
    def setUp(self):
        tmp=tempfile.TemporaryDirectory(dir=CLI.parent)
        self.addCleanup(tmp.cleanup)
        self.server=serve(Path(tmp.name), self.model)
        thread=threading.Thread(target=self.server.serve_forever,args=(0.02,))
        thread.start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(thread.join,3)
        self.addCleanup(self.server.shutdown)

    def request(self, path, body=None, expected=200, **headers):
        c=http.client.HTTPConnection(self.server.host,timeout=10)
        try:
            h={'Origin':'http://'+self.server.host,'Content-Type':'application/json'}
            h.update(headers)
            c.request('GET' if body is None else 'POST',path,body,h)
            r=c.getresponse()
            raw=r.read()
            self.assertEqual(r.status,expected)
            self.assertEqual(r.getheader('Cache-Control'),'no-store')
            if expected!=200:
                self.assertEqual(raw,b'')
                return
            return json.loads(raw) if path in ['/runs','/tasks'] else raw
        finally:
            c.close()


class LocalTest(WorkbenchTest):
    def test_question_mode_is_opt_in(self):
        self.request('/ask', '{}', 404)
        self.request('/repair-demo', '{}', 404)
        self.request('/ask.js', expected=404)

    def test_dispatch(self):
        self.assertEqual(self.request('/runs'),[])
        report=json.dumps(dict(id='a'*32,text='写一份周报 30%，65%，90%'))
        draft=self.request('/tasks',report)
        self.assertIn('Latest 90%',draft['text'])
        self.assertEqual(draft['status'], 'drafted')
        self.request('/tasks', report.replace('30%', '31%'), 409)
        self.assertEqual(draft,self.request('/tasks',report))
        reply=self.request('/tasks',json.dumps(dict(id='b'*32,text='生成回复 82%，71%')))
        self.assertIn('71%',reply['text'])
        self.assertIn('82%',reply['text'])
        self.assertEqual([r['id'] for r in self.request('/runs')],[draft['run_id'],reply['run_id']])
        with patch.object(self.server.session,'history',side_effect=OSError):
            self.request('/runs',expected=503)
        self.assertEqual(len(self.request('/runs')),2)

    def test_reject(self):
        for text in ['发送回复 10','周报 101','周报 -2','周报 0.5','周报 '+'1 '*13]:
            self.request('/tasks',json.dumps(dict(id='a'*32,text=text)),400)
        valid=json.dumps(dict(id='a'*32,text='report 77'))
        self.request('/tasks',valid,403,Origin='http://example.invalid')
        self.request('/tasks',valid,403,Host='example.invalid')
        self.request('/tasks',valid,415,**{'Content-Type':'text/plain'})
        self.request('/tasks', '', 413, **{'Content-Length': '2049'})
        self.request('/tasks',valid[:-1]+',"text":"reply 2"}',400)
        self.request('/tasks',valid[:-1]+',"project":"elsewhere"}',400)
        self.assertEqual(self.request('/runs'),[])
        self.server.session.keys=set(range(100))
        self.request('/tasks',valid,429)
        self.assertEqual(self.request('/runs'),[])

    def test_rejects_mismatched_receipt(self):
        data = json.dumps(dict(id='a'*32, text='report 42'))
        with patch.object(self.server.session, 'invoke', return_value=[{'id':'other', 'status':'drafted'}]):
            self.request('/tasks', data, 503)

    def test_static(self):
        for name in ['/','/app.js','/app.css']:
            self.assertTrue(self.request(name))
        self.request('/app.py',expected=404)
        self.request('/runs',expected=403,Host='invalid')

    def test_receipt_lost_after_cli_commit(self):
        request=json.dumps(dict(id='e'*32,text='周报 42%'))
        original=self.server.session.invoke
        def lost(*args,**kwargs):
            original(*args,**kwargs)
            raise OSError('synthetic receipt loss')
        with patch.object(self.server.session,'invoke',side_effect=lost):
            self.request('/tasks',request,503)
        receipt=self.request('/tasks',request)
        self.assertEqual(receipt['run_id'],1)
        self.assertEqual(len(self.request('/runs')),1)
        self.assertIn('42%',receipt['text'])

    def test_history_does_not_wait_for_idle_preconnect(self):
        with ThreadPoolExecutor(max_workers=1) as pool:
            idle = http.client.HTTPConnection(self.server.host, timeout=8)
            idle.connect()
            try:
                self.assertEqual(pool.submit(self.request, '/runs').result(timeout=2), [])
            finally:
                idle.close()

    def test_concurrent_retries_share_the_last_slot(self):
        self.server.session.keys = {format(n, '032x') for n in range(99)}
        gate = threading.Barrier(4)
        def submit(_):
            gate.wait(timeout=4)
            return self.request('/tasks', json.dumps(dict(id='f'*32, text='report 20 40')))
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(submit, range(4)))
        self.assertEqual([r['run_id'] for r in results], [1]*4)
        self.assertEqual(len(self.server.session.keys), 100)
        self.request('/tasks', json.dumps(dict(id='e'*32, text='report 20 40')), 429)
        self.assertEqual(len(self.request('/runs')), 1)

    def test_localized_input_and_missing_observations(self):
        def submit(n,text,status):
            return self.request('/tasks',json.dumps(dict(id=format(n,'032x'),text=text)),status)
        for n,text in enumerate(['周报 10,,20','周报 10%， ，20%','回复 10、,20','回复 2.5%','周报 １２３％']):
            with self.subTest(text=text):
                submit(n,text,400)
        self.assertEqual(self.request('/runs'),[])
        expected='Draft report. Observations 3. Range 0% to 100%. Latest 75%.'
        for n,text in enumerate(['周报：０％、１００％、７５％','帮我写一份周报 0%, 100%, 75%', '进度报告：\n0%\n100%\n75%', 'Report: 0 100 75'],10):
            self.assertEqual(submit(n,text,200)['text'],expected)

    def test_fragmented_body_shares_header_deadline_and_releases_slot(self):
        self.server.read_budget = 0.5
        body = json.dumps(dict(id='b'*32, text='reply 50')).encode()
        host = self.server.host
        headers = (f'POST /tasks HTTP/1.0\r\nHost: {host}\r\nOrigin: http://{host}\r\n'
                   f'Content-Type: application/json\r\nContent-Length: {len(body)}\r\n')
        released = threading.Event()
        original = self.server.process_request_thread

        def observe(*args):
            original(*args)
            released.set()

        with patch.object(self.server, 'process_request_thread', side_effect=observe):
            with socket.create_connection(self.server.server_address, timeout=2) as client:
                client.sendall(headers.encode())
                for part in [b'\r\n', *(body[i:i+1] for i in range(12))]:
                    if released.wait(0.1):
                        break
                    try:
                        client.sendall(part)
                    except (BrokenPipeError, ConnectionResetError):
                        break
                self.assertTrue(released.wait(0.2))
                self.assertFalse(self.server.connections)
        self.assertEqual(self.request('/runs'), [])

    def test_close_wakes_incomplete_headers(self):
        ready = threading.Event()
        original = self.server.finish_request
        def entered(*args):
            ready.set()
            return original(*args)
        with patch.object(self.server, 'finish_request', side_effect=entered):
            with ThreadPoolExecutor(max_workers=1) as pool:
                with socket.create_connection(self.server.server_address, timeout=2) as client:
                    client.sendall(b'GET /runs HTTP/1.0\r\nHost: ')
                    self.assertTrue(ready.wait(2))
                    self.server.shutdown()
                    pool.submit(self.server.server_close).result(timeout=2)
                    self.assertFalse(self.server.connections)

    def test_series_validation_never_creates_runs(self):
        valid = ['report 10', '回复 80 90']
        self.assertEqual(self.request('/validate', json.dumps(valid)), b'{"valid":true}')
        for invalid in [valid[:1], valid * 5, valid + ['report 101'], valid + [None], {'text':'report 1'}]:
            self.request('/validate', json.dumps(invalid), 400)
        self.request('/validate', json.dumps(valid), 403, Origin='http://example.invalid')
        self.assertEqual(self.request('/runs'), [])
        self.assertFalse(self.server.session.keys)


class QuestionTest(WorkbenchTest):
    model = 'fixture'

    def test_routes_and_validation(self):
        self.assertIn(b'/ask.js', self.request('/'))
        self.assertTrue(self.request('/ask.js'))
        self.request('/runs', expected=404)
        self.request('/tasks', '{}', 404)
        valid = dict(question='why', files=['sample'])
        self.request('/ask', json.dumps(valid), 403, Origin='http://example.invalid')
        for data in [None, dict(valid, path='/tmp'), dict(valid, port=9999), dict(valid, question='  '),
                     dict(valid, question='x\0'), dict(valid, question='猫'*1400),
                     *[dict(valid, files=v) for v in [[], [''], ['x']*5, 'abc', [None], ['x'*65537]]]]:
            self.request('/ask', json.dumps(data), 400)
        # The server rejects oversized headers before reading the body.
        self.request('/ask', '', 413, **{'Content-Length': '524289'})
        self.assertEqual(self.server.session.remaining, 100)

    def test_cli_is_bounded_and_cleans_up(self):
        session = self.server.session
        request = json.dumps(dict(question='--help', files=['a', 'b']))
        with session.admission:
            self.request('/ask', request, 409)
        with patch('app.subprocess.run', side_effect=OSError):
            self.request('/ask', request, 503)
        self.assertEqual(list(session.root.iterdir()), [])
        session.remaining = 0
        self.request('/ask', request, 429)

    def test_real_cli_uses_fresh_inputs_and_usage(self):
        from evals.fixture import model_server
        session = self.server.session
        for inputs in [['answer = 42'], ['a', 'answer = 42']]:
            actions = [{'action':'read','start':1}, {'action':'answer','text':'42','lines':[len(inputs)]}]
            with model_server(actions) as port:
                session.port = port
                response = json.loads(self.request('/ask', json.dumps(dict(question='--help', files=inputs))))
            self.assertEqual(response['text'], '42')
            self.assertEqual(response['evidence'][0].get('file', 1), len(inputs))
            self.assertEqual(response['evidence'][0]['line'], 1)
            self.assertEqual(response['usage']['input'], 14)
            self.assertEqual(response['usage']['output'], 6)
            self.assertEqual(list(session.root.iterdir()), [])

    def test_demo_uses_only_the_fixed_fixture_and_shared_limits(self):
        session = self.server.session
        for payload in [{'files':['x']}, {'repo':'.'}, {'question':'q'}, None, []]:
            self.request('/repair-demo', json.dumps(payload), 400)
        self.request('/repair-demo', '{}', 403, Origin='http://example.invalid')
        with session.admission:
            self.request('/repair-demo', '{}', 409)
        self.assertEqual(session.remaining, 100)
        with patch('app.repair_demo', side_effect=OSError):
            self.request('/repair-demo', '{}', 503)
        self.assertEqual(session.remaining, 99)
        self.assertEqual(list(session.root.iterdir()), [])

    @unittest.skipUnless(os.getenv('GITHUB_ACTIONS') or os.getenv('CATD_TEST_SANDBOX'),
                         'requires a working repair sandbox')
    def test_repair_demo_retries_in_the_real_sandbox(self):
        from evals.fixture import model_server
        session = self.server.session
        actions = [dict(line=2, replacement='return x // 10 + 1'),
                   dict(line=2, replacement='return (x + 9) // 10')]
        with model_server(actions) as port:
            session.port = port
            result = json.loads(self.request('/repair-demo', '{}'))
        self.assertEqual(result['baseline_failures'], 1)
        self.assertEqual(result['tests'], 1)
        self.assertEqual(result['attempts'], 2)
        self.assertEqual(result['usage']['calls'], 2)
        self.assertIn('+    return (x + 9) // 10', result['patch'])
        self.assertEqual(list(session.root.iterdir()), [])
