"""Temporary loopback workbench for synthetic drafts or local file questions."""
import argparse
import io
import json
import os
import re
import socket
import subprocess
import tempfile
from socketserver import ThreadingMixIn
from threading import Lock
from time import monotonic
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
CLI = HERE.parents[1] / 'target' / 'release' / ('catd.exe' if os.name == 'nt' else 'catd')
ASSETS = {'/': ('home.html', 'text/html'), '/app.js': ('app.js', 'text/javascript'),
          '/app.css': ('app.css', 'text/css')}


def parse(text):
    if not isinstance(text, str) or len(text) > 240:
        raise ValueError
    text = text.strip().translate(str.maketrans('０１２３４５６７８９％，、：', '0123456789%,,:')).lower()
    match = re.fullmatch(r'(?:帮我)?(?:写|生成)?(?:一份|一条)?(周报|进度报告|回复|report|reply)(?:\s*:\s*|\s+)(.+)', text, re.S)
    if not match:
        raise ValueError
    # Split fields first so a missing observation cannot silently disappear.
    fields = re.split(r'\s*,\s*|\s+', match[2])
    if not 1 <= len(fields) <= 12 or any(not re.fullmatch(r'[0-9]{1,3}%?', f) for f in fields):
        raise ValueError
    values = [int(f.rstrip('%')) for f in fields]
    if max(values) > 100:
        raise ValueError
    return ('progress_question' if match[1] in ('回复', 'reply') else 'progress_summary'), values


def unique(pairs):
    if len(dict(pairs)) != len(pairs):
        raise ValueError
    return dict(pairs)


class Session:
    def __init__(self, root):
        self.root = root
        self.keys = set()
        self.admission = Lock()
        for kind in ['report', 'reply']:
            self.invoke('policy', kind, '--limit', '12')

    def invoke(self, action, *args, data=None):
        cmd = [CLI, '--db', self.root/'ledger', '--json', action, '--project', self.root, *args]
        result = subprocess.run(cmd, cwd=self.root, capture_output=True, input=json.dumps(data).encode(),
                                check=True, timeout=8, env={})
        return json.loads(result.stdout)

    def submit(self, request):
        if not isinstance(request, dict) or set(request) != {'id', 'text'}:
            raise ValueError
        key = request['id']
        if not isinstance(key, str) or not re.fullmatch('[0-9a-f]{32}', key):
            raise ValueError
        kind, values = parse(request['text'])
        with self.admission:
            if key not in self.keys and len(self.keys) >= 100:
                raise OverflowError
            self.keys.add(key)
        event = {'id': key, 'kind': kind, 'values': values}
        receipts = self.invoke('batch', data=[event])
        if (not isinstance(receipts, list) or len(receipts) != 1
                or not isinstance(receipts[0], dict) or receipts[0].get('id') != key):
            raise OSError('unexpected batch receipt')
        return receipts[0]

    def history(self):
        return self.invoke('dashboard')['ledger']['runs']


def repair_demo(root):
    # Only these fixed inputs enter the throwaway repository.
    if os.name != 'posix':
        raise OSError('unsupported repair sandbox')
    (root/'sample.py').write_bytes(b'def calculate(x):\n    return x // 10\n')
    checks = ''.join(f'        self.assertEqual(calculate({x}), {y})\n'
                     for x, y in [(0, 0), (1, 1), (10, 1), (11, 2), (109, 11)])
    (root/'test_sample.py').write_bytes(('import unittest\nfrom sample import calculate\n'
        'class Case(unittest.TestCase):\n    def test_values(self):\n' + checks).encode())
    for args in [['init', '-q', '--template='], ['add', 'sample.py', 'test_sample.py'],
                 ['-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'demo']]:
        subprocess.run(['git', *args], cwd=root, capture_output=True, check=True, timeout=3,
                       env={'PATH':'/usr/bin:/bin', 'GIT_CONFIG_GLOBAL':'/dev/null', 'GIT_CONFIG_NOSYSTEM':'1'})
    return ['repair', '--repo', '.', '--file', 'sample.py', '--test', 'test_sample.py']


class Questions:
    def __init__(self, root, model, port):
        self.root = root
        self.model = model
        self.port = port
        self.admission = Lock()
        self.remaining = 100

    @staticmethod
    def validate(data):
        if not isinstance(data, dict) or set(data) != {'question', 'files'}:
            raise ValueError
        question, files = data['question'], data['files']
        if (not isinstance(question, str) or not question.strip() or '\0' in question
                or len(question.encode()) > 4096 or not isinstance(files, list)
                or not 1 <= len(files) <= 4 or any(not isinstance(text, str) or not text
                    or '\0' in text or len(text.encode()) > 65536 for text in files)):
            raise ValueError
        return question, files

    def submit(self, data, *, demo):
        if demo:
            if data != {}:
                raise ValueError
            question, files = 'Fix the failing test.', []
        else:
            question, files = self.validate(data)
        if not self.admission.acquire(blocking=False):
            raise BlockingIOError
        try:
            if self.remaining == 0:
                raise OverflowError
            self.remaining -= 1
            with tempfile.TemporaryDirectory(dir=self.root) as tmp:
                cli = [CLI, '--db', Path(tmp)/'ledger', '--json']
                args = repair_demo(Path(tmp)) if demo else ['ask']
                args.extend(['--model=' + self.model, '--port', str(self.port),
                             '--timeout-secs', '45', '--max-output-tokens', '1024'])
                if len(files) > 1:
                    args.append('--across')
                for i, text in enumerate(files):
                    path = Path(tmp)/f'input{i}.txt'
                    path.write_bytes(text.encode())
                    args.extend(['--file', path])

                def call(args, timeout):
                    result = subprocess.run(cli + args, cwd=tmp, capture_output=True,
                                            check=True, timeout=timeout, env={})
                    return json.loads(result.stdout)

                answer = call(args + ['--', question], 55)
                answer['usage'] = call(['status'], 5)['totals']
                return answer
        finally:
            self.admission.release()


class RequestReader(io.RawIOBase):
    """Share one deadline across all reads, including buffered header lines."""
    def __init__(self, connection, deadline):
        self.connection = connection
        self.deadline = deadline

    def readable(self):
        return True

    def readinto(self, buffer):
        remaining = self.deadline - monotonic()
        if remaining <= 0:
            raise TimeoutError
        self.connection.settimeout(remaining)
        return self.connection.recv_into(buffer)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def setup(self):
        super().setup()
        self.rfile.close()
        self.deadline = monotonic() + self.server.read_budget
        self.rfile = io.BufferedReader(RequestReader(self.connection, self.deadline))

    def respond(self, status, body=b'', mime='application/json'):
        self.connection.settimeout(5)
        self.send_response(status)
        self.send_header('Content-Type', mime + '; charset=utf-8')
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Cross-Origin-Resource-Policy', 'same-origin')
        self.send_header('Content-Security-Policy', "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
        self.end_headers()
        self.wfile.write(body)

    def local(self):
        return not self.server.closing and self.headers.get_all('Host') == [self.server.host]

    def do_GET(self):
        if monotonic() >= self.deadline or not self.local():
            return self.respond(403)
        if self.path in self.server.assets:
            name, mime = self.server.assets[self.path]
            return self.respond(200, (HERE/name).read_bytes(), mime)
        if self.server.questions or self.path != '/runs':
            return self.respond(404)
        try:
            runs = self.server.session.history()
        except (subprocess.SubprocessError, OSError, ValueError):
            return self.respond(503)
        self.respond(200, json.dumps(runs).encode())

    def do_POST(self):
        if not self.local() or self.headers.get_all('Origin') != ['http://' + self.server.host]:
            return self.respond(403)
        paths = ('/ask', '/repair-demo') if self.server.questions else ('/tasks', '/validate')
        if self.path not in paths:
            return self.respond(404)
        if self.headers.get_all('Content-Type') != ['application/json'] or 'Transfer-Encoding' in self.headers:
            return self.respond(415)
        sizes = self.headers.get_all('Content-Length', [])
        limit = 512 * 1024 if self.server.questions else 2048
        if len(sizes) != 1 or not re.fullmatch('[0-9]{1,6}', sizes[0]) or int(sizes[0]) > limit:
            return self.respond(413)
        try:
            raw = self.rfile.read(int(sizes[0]))
            if self.server.closing or monotonic() >= self.deadline or len(raw) != int(sizes[0]):
                raise ValueError
            data = json.loads(raw.decode('utf8'), object_pairs_hook=unique)
            if self.server.questions:
                try:
                    answer = self.server.session.submit(data, demo=self.path == '/repair-demo')
                except BlockingIOError:
                    return self.respond(409)
                return self.respond(200, json.dumps(answer).encode())
            if self.path == '/validate':
                if not isinstance(data, list) or not 2 <= len(data) <= 8:
                    raise ValueError
                for line in data:
                    parse(line)
                return self.respond(200, b'{"valid":true}')
            receipt = self.server.session.submit(data)
        except OverflowError:
            return self.respond(429)
        except (ValueError, RecursionError):
            return self.respond(400)
        except (subprocess.SubprocessError, OSError):
            return self.respond(503)
        if receipt.get('status') != 'drafted':
            return self.respond(409)
        self.respond(200, json.dumps(receipt).encode())


class LocalServer(ThreadingMixIn, HTTPServer):
    # Browsers may open an idle connection before fetching assets. Keep the
    # accept loop free and wait for active handlers before deleting the ledger.
    def __init__(self, address, handler):
        self.connections = set()
        self.closing = False
        self.lock = Lock()
        self.read_budget = 5
        super().__init__(address, handler)

    def process_request(self, request, address):
        with self.lock:
            if self.closing or len(self.connections) >= 6:
                self.shutdown_request(request)
                return
            self.connections.add(request)
        try:
            super().process_request(request, address)
        except Exception:
            with self.lock:
                self.connections.discard(request)
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            with self.lock:
                self.connections.discard(request)

    def server_close(self):
        # Wake incomplete reads before ThreadingMixIn joins the handlers.
        with self.lock:
            self.closing = True
            for connection in self.connections:
                try:
                    connection.shutdown(socket.SHUT_RD)
                except OSError:
                    pass  # Handler already closed this socket.
        super().server_close()


def serve(root, model=None, port=11434):
    session = Session(root) if model is None else Questions(root, model, port)
    server = LocalServer(('127.0.0.1', 0), Handler)
    server.host = '127.0.0.1:' + str(server.server_port)
    server.session = session
    server.questions = model is not None
    server.assets = ASSETS if model is None else {
        '/': ('ask.html', 'text/html'), '/ask.js': ('ask.js', 'text/javascript'),
        '/app.css': ASSETS['/app.css']}
    return server


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--model', help='Use a trusted offline chat model for file questions')
    parser.add_argument('--port', type=int, default=11434)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535 or (args.model is not None and
            (not args.model.strip() or not args.model.isprintable() or len(args.model.encode()) > 256)):
        parser.error('invalid model or port')
    if not CLI.is_file():
        raise SystemExit('Build catd first with cargo build --release --locked')
    with tempfile.TemporaryDirectory(dir=CLI.parent) as tmp, serve(Path(tmp), args.model, args.port) as server:
        print('http://' + server.host, flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
