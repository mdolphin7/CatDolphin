"""Watch one synthetic repair batch from a bounded dashboard JSONL pipe on macOS or Linux."""
import json
import os
import secrets
import select
import sys
from threading import Thread
from time import monotonic, sleep

from app import Handler, LocalServer, HERE, unique

ASSETS = {'/': ('index.html', 'text/html'), '/view.css': ('view.css', 'text/css'),
          '/view.js': ('view.js', 'text/javascript'), '/frames.js': ('frames.js', 'text/javascript')}
COUNTERS = ('calls', 'input', 'output', 'cached', 'known_cost_microusd', 'unpriced_calls',
            'unreported_calls', 'invalid_calls')
STATES = ('running', 'succeeded', 'failed', 'cancelled')
MAX_LINE = 16384


def require(valid):
    if not valid:
        raise ValueError('invalid session frame')


def sanitize(data, previous):
    # Rebuild from counters and fixed labels. Only enumerated states pass through.
    require(data['project_reviews'] == [] and data['more_reviews'] is False)
    runs = data['ledger']['runs']
    require(isinstance(runs, list) and len(previous) <= len(runs) <= 9)
    if previous and previous[0]['state'] != 'running':
        require(len(runs) == len(previous))
    clean = []
    for i, run in enumerate(runs):
        require(type(run['id']) is int and run['id'] == i + 1)
        require(run['label'] == ('repair' if i else 'repair_batch'))
        parent = run['parent']
        require((type(parent) is int and parent == 1) if i else parent is None)
        state = run['state']
        require(state in STATES)
        usage = {key: run['usage'][key] for key in COUNTERS}
        require(all(type(n) is int and 0 <= n < 2**53 for n in usage.values()))
        require(usage['cached'] <= usage['input'] and usage['invalid_calls'] <= usage['unreported_calls'])
        require(usage['unpriced_calls'] <= usage['calls'] and usage['calls'] + usage['unreported_calls'] <= 4)
        require(usage['calls'] or not (usage['input'] or usage['output'] or usage['known_cost_microusd']))
        require(i or not any(usage.values()))
        if i and state == 'succeeded':
            require(usage['calls'] and not usage['unreported_calls'])
        if i and state == 'cancelled':
            require(i == len(runs)-1 and runs[0]['state'] in ('running', 'cancelled', 'failed'))
        row = dict(id=i+1, parent=1 if i else None, label=f'Repair {i}' if i else 'Repair batch',
                   state=state, usage=usage)
        if i < len(previous):
            old = previous[i]
            require(old['state'] == 'running' or old == row)
            require(all(usage[k] >= old['usage'][k] for k in COUNTERS))
        clean.append(row)
    active = sum(r['state'] == 'running' for r in clean)
    children = active - int(bool(clean) and clean[0]['state'] == 'running')
    require(children == 0 or (children == 1 and active == 2 and clean[-1]['state'] == 'running'))
    if clean and clean[0]['state'] == 'succeeded':
        require(len(clean) >= 3 and all(r['state'] == 'succeeded' for r in clean))
    totals = {k: sum(r['usage'][k] for r in clean) for k in COUNTERS}
    require(all(n < 2**53 for n in totals.values()) and totals['input'] + totals['output'] < 2**53)
    ledger = dict(runs=clean, totals=totals, active=active, active_children=children,
                  runs_without_usage=sum(not r['usage']['calls'] for r in clean))
    for key in ('active', 'active_children', 'runs_without_usage'):
        require(type(data['ledger'][key]) is int and data['ledger'][key] == ledger[key])
    require(all(type(data['ledger']['totals'][k]) is int and data['ledger']['totals'][k] == v
                for k, v in totals.items()))
    return dict(ledger=ledger, project_reviews=[], more_reviews=False)


class WatchHandler(Handler):
    def do_POST(self):
        self.respond(405)

    def do_GET(self):
        if not self.local() or monotonic() >= self.deadline:
            return self.respond(403)
        if self.path in ASSETS:
            name, mime = ASSETS[self.path]
            body = (HERE.parent/name).read_bytes()
            if self.path == '/':
                count = self.server.planned
                attr = '' if count is None else f' data-planned="{count}"'
                body = body.replace(b'<body>', f'<body data-watch="{self.server.session}"{attr}>'.encode())
                body = body.replace(b"default-src 'none';", b"default-src 'none'; connect-src 'self';")
            return self.respond(200, body, mime)
        if self.path != '/frame' or self.headers.get_all('X-CatDolphin-Watch') != [self.server.session]:
            return self.respond(403)
        state, frame, updated = self.server.snapshot
        if state == 'live' and monotonic() - updated > 5:
            state = 'stale'
        self.respond(200, json.dumps(dict(state=state, frame=frame)).encode())


def serve(planned=None):
    require(planned is None or (type(planned) is int and 2 <= planned <= 8))
    server = LocalServer(('127.0.0.1', 0), WatchHandler)
    server.planned = planned
    server.host = '127.0.0.1:' + str(server.server_port)
    server.session = secrets.token_hex(16)
    server.snapshot = ('waiting', None, monotonic())
    return server


def consume(server, fd, deadline):
    buffer = b''
    previous = []
    frame = None
    remaining = 60
    state = 'ended'
    try:
        while remaining and monotonic() < deadline:
            if not select.select([fd], [], [], 1)[0]:
                continue
            chunk = os.read(fd, MAX_LINE)
            if not chunk:
                require(not buffer)
                break
            buffer += chunk
            while b'\n' in buffer:
                line, buffer = buffer.split(b'\n', 1)
                require(len(line) <= MAX_LINE)
                frame = sanitize(json.loads(line.decode('utf8'), object_pairs_hook=unique), previous)
                previous = frame['ledger']['runs']
                # Drain repeated final frames from a bounded CLI pipe without
                # blocking its producer or admitting a second session.
                if previous and previous[0]['state'] != 'running':
                    state = 'finished'
                server.snapshot = (state if state == 'finished' else ('live' if previous else 'waiting'),
                                   frame, monotonic())
                remaining -= 1
                if not remaining:
                    break
            require(len(buffer) <= MAX_LINE)
    except (OSError, ValueError, TypeError, KeyError, RecursionError):
        state = 'invalid'
    server.snapshot = (state, frame, monotonic())


if __name__ == '__main__':
    if len(sys.argv) != 1 or sys.stdin.isatty() or os.name != 'posix':
        raise SystemExit('Pipe dashboard JSONL from a dedicated repair session on macOS or Linux.')
    with serve() as server:
        worker = Thread(target=server.serve_forever)
        worker.start()
        try:
            print('http://' + server.host, flush=True)
            consume(server, sys.stdin.fileno(), monotonic() + 300)
            sys.stdin.close()
            sleep(180)
        except KeyboardInterrupt:
            pass
        finally:
            server.shutdown()
            worker.join()
