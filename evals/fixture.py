"""Short-lived loopback model for CLI integration tests."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import threading


STALL = object()


@contextmanager
def model_server(actions, *, report_usage=True, requests=None, completion_tokens=3):
    actions = iter(actions)

    class Model(BaseHTTPRequestHandler):
        def do_POST(self):
            self.connection.settimeout(5)
            body = self.rfile.read(int(self.headers['Content-Length']))
            if requests is not None:
                requests.append(json.loads(body))
            action = next(actions)
            if action is STALL:
                # Wait for client cancellation, bounded by the socket timeout.
                try:
                    self.rfile.read(1)
                except ConnectionResetError:
                    pass
                return
            edit = json.dumps(action)
            reply = json.dumps(dict(choices=[dict(message=dict(content=edit))],
                                    usage=dict(prompt_tokens=7, completion_tokens=completion_tokens) if report_usage else None)).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)

    with HTTPServer(('127.0.0.1', 0), Model) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield server.server_port
        finally:
            server.shutdown()
            worker.join()
