"""Temporary, loopback-only task entry for synthetic percentages."""
import json
import os
import re
import subprocess
import tempfile
from socketserver import ThreadingMixIn
from threading import BoundedSemaphore, Lock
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


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def setup(self):
        super().setup()
        self.connection.settimeout(5)

    def respond(self, status, body=b'', mime='application/json'):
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
        return self.headers.get_all('Host') == [self.server.host]

    def do_GET(self):
        if not self.local():
            return self.respond(403)
        if self.path in ASSETS:
            name, mime = ASSETS[self.path]
            return self.respond(200, (HERE/name).read_bytes(), mime)
        if self.path != '/runs':
            return self.respond(404)
        try:
            runs = self.server.session.history()
        except (subprocess.SubprocessError, OSError, ValueError):
            return self.respond(503)
        self.respond(200, json.dumps(runs).encode())

    def do_POST(self):
        if not self.local() or self.headers.get_all('Origin') != ['http://' + self.server.host]:
            return self.respond(403)
        if self.path != '/tasks':
            return self.respond(404)
        if self.headers.get_all('Content-Type') != ['application/json'] or 'Transfer-Encoding' in self.headers:
            return self.respond(415)
        sizes = self.headers.get_all('Content-Length', [])
        if len(sizes) != 1 or not re.fullmatch('[0-9]{1,4}', sizes[0]) or int(sizes[0]) > 2048:
            return self.respond(413)
        try:
            raw = self.rfile.read(int(sizes[0]))
            if len(raw) != int(sizes[0]):
                raise ValueError
            receipt = self.server.session.submit(json.loads(raw.decode('utf8'), object_pairs_hook=unique))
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
        self.slots = BoundedSemaphore(6)
        super().__init__(address, handler)

    def process_request(self, request, address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, address)
        except Exception:
            self.slots.release()
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.slots.release()


def serve(root):
    session = Session(root)
    server = LocalServer(('127.0.0.1', 0), Handler)
    server.host = '127.0.0.1:' + str(server.server_port)
    server.session = session
    return server


if __name__ == '__main__':
    if not CLI.is_file():
        raise SystemExit('Build catd first with cargo build --release --locked')
    with tempfile.TemporaryDirectory(dir=CLI.parent) as tmp, serve(Path(tmp)) as server:
        print('http://' + server.host, flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
