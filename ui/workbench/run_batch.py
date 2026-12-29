"""Run a fixed trial or a reviewed synthetic batch from stdin with a read-only loopback viewer."""
import argparse
from contextlib import nullcontext
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
from threading import Thread
from time import monotonic, sleep

from app import CLI, unique
from watch import sanitize, serve


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--trial', action='store_true', help='Run the built-in synthetic repair pair only')
    parser.add_argument('tasks', nargs='*', help='Two to eight distinct reviewed names, in order')
    parser.add_argument('--verify-pair', action='store_true', help='Verify exactly two reviewed repairs together')
    parser.add_argument('--preflight-integration', action='store_true',
                        help='Check reviewed cross-file integration inputs before model calls')
    parser.add_argument('--repo', type=Path)
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--attempts', type=int, choices=range(1, 5))
    parser.add_argument('--max-output-tokens', type=int)
    parser.add_argument('--timeout-secs', type=int, help='Seconds per task, up to 240 in total')
    parser.add_argument('--delay', type=int, default=5, help='Seconds before starting (0–10)')
    parser.add_argument('--linger', type=int, default=30, help='Seconds to keep the result visible (0–180)')
    args = parser.parse_args()
    if args.preflight_integration and (args.trial or not args.verify_pair):
        parser.error('--preflight-integration requires an external plan and --verify-pair')
    if args.trial and (not args.model.strip() or not args.model.isprintable() or len(args.model.encode()) > 256):
        parser.error('Expected a local model alias of up to 256 bytes')
    if os.name != 'posix' or not CLI.is_file():
        parser.error('Use macOS or Linux with a release build')
    options = (args.repo, args.attempts, args.max_output_tokens, args.timeout_secs)
    if args.trial:
        if args.tasks or args.verify_pair or any(value is not None for value in options):
            parser.error('The trial fixes its own project, pair and budgets')
        # Resolve the bundled generator from this checkout, never from the trial project.
        sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
        from evals.watch_trial import TASKS
        args.tasks, args.verify_pair = TASKS, True
        args.attempts, args.max_output_tokens, args.timeout_secs = 4, 1024, 45
    elif sys.stdin.isatty() or any(value is None for value in options):
        parser.error('Supply --repo, --attempts, --max-output-tokens, --timeout-secs and a reviewed plan on stdin')
    if (not 2 <= len(args.tasks) <= 8 or len(set(args.tasks)) != len(args.tasks)
            or any(not re.fullmatch('[A-Za-z_][A-Za-z_0-9]{0,127}', name) for name in args.tasks)):
        parser.error('Expected two to eight distinct task names')
    if args.verify_pair and len(args.tasks) != 2:
        parser.error('Pair verification requires exactly two tasks')
    if (not 1 <= args.port <= 65535 or not 1 <= args.max_output_tokens <= 2**32-1
            or not 1 <= args.timeout_secs * len(args.tasks) <= 240
            or not 0 <= args.delay <= 10 or not 0 <= args.linger <= 180):
        parser.error('Invalid endpoint, budget or display interval')
    return args


def stop(child):
    if child.poll() is not None:
        return
    child.send_signal(signal.SIGINT)
    try:
        child.wait(timeout=8)
    except subprocess.TimeoutExpired:
        # The child owns a separate session. Never signal the operator's group.
        os.killpg(child.pid, signal.SIGKILL)
        child.wait(timeout=3)


def run(args, server, root, interrupted, plan):
    if args.trial:
        from evals.watch_trial import trial
        args.repo = root.resolve()/'repo'
        plan.write(json.dumps(trial(args.repo)).encode())
        plan.seek(0)
    cli = [CLI, '--json', '--db', root/'ledger']
    command = cli + ['repair', args.tasks[0], '--plan-stdin', '--repo', args.repo.resolve(),
                     '--model=' + args.model, '--port', str(args.port), '--attempts', str(args.attempts),
                     '--max-output-tokens', str(args.max_output_tokens), '--timeout-secs', str(args.timeout_secs)]
    for name in args.tasks[1:]:
        command.extend(['--also', name])
    if args.verify_pair:
        command.append('--verify-pair')
    if args.preflight_integration:
        command.append('--preflight-integration')
    planned = len(args.tasks)
    previous = []

    def sample():
        nonlocal previous
        raw = subprocess.check_output(cli + ['dashboard', '--project', root], stdin=subprocess.DEVNULL,
                                      env={}, timeout=4)
        frame = sanitize(json.loads(raw, object_pairs_hook=unique), previous)
        previous = frame['ledger']['runs']
        if len(previous) > planned + 1 or (previous and previous[0]['state'] == 'succeeded'
                                           and len(previous) != planned + 1):
            raise ValueError('unexpected repair count')
        return frame

    sample()
    print('http://' + server.host, file=sys.stderr, flush=True)
    for _ in range(10 * args.delay):
        if interrupted():
            return 130
        sleep(0.1)
    if interrupted():
        return 130
    # Only the repair CLI inherits the plan and the bounded report output.
    deadline = monotonic() + args.timeout_secs * len(args.tasks) + 20
    with subprocess.Popen(command, stdin=plan, env={}, start_new_session=True) as child:
        try:
            while child.poll() is None:
                if interrupted() or monotonic() >= deadline:
                    stop(child)
                    break
                frame = sample()
                if previous and previous[0]['state'] == 'running':
                    server.snapshot = ('live', frame, monotonic())
                sleep(0.4)
        finally:
            stop(child)
        final = sample()
        if not previous or final['ledger']['active']:
            raise ValueError('missing final state')
        state = previous[0]['state']
        if (child.returncode == 0) != (state == 'succeeded'):
            raise ValueError('inconsistent final state')
        server.snapshot = ('finished', final, monotonic())
        return 130 if state == 'cancelled' else child.returncode


def main():
    args = arguments()
    cancelled = False

    def interrupt(*_):
        nonlocal cancelled
        cancelled = True

    signal.signal(signal.SIGINT, interrupt)
    signal.signal(signal.SIGTERM, interrupt)
    with tempfile.TemporaryDirectory(dir=CLI.parent) as folder, serve(len(args.tasks)) as server:
        worker = Thread(target=server.serve_forever)
        worker.start()
        try:
            try:
                with (tempfile.TemporaryFile(dir=folder) if args.trial else nullcontext()) as plan:
                    code = run(args, server, Path(folder), lambda: cancelled, plan)
            except (OSError, subprocess.SubprocessError, KeyError, ValueError, TypeError):
                server.snapshot = ('invalid', server.snapshot[1], monotonic())
                print('Batch or observation failed. No confirmed final state.', file=sys.stderr)
                return 130 if cancelled else 1
            if cancelled:
                sleep(min(args.linger, 2))
            else:
                for _ in range(10 * args.linger):
                    if cancelled:
                        break
                    sleep(0.1)
            return code
        finally:
            server.shutdown()
            worker.join()


if __name__ == '__main__':
    raise SystemExit(main())
