"""Select and confirm a reviewed synthetic repair from the terminal."""
import argparse
import json
from pathlib import Path
import signal
import subprocess
import sys
import termios


CLI = Path(__file__).resolve().parents[1] / 'target/release/catd'


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--repo', required=True, type=Path)
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', required=True, type=int)
    parser.add_argument('--verify-pair', action='store_true')
    args = parser.parse_args()
    if sys.stdin.isatty() or not sys.stderr.isatty():
        parser.error('Supply a reviewed plan on stdin and use a terminal for prompts')
    if (not 1 <= args.port <= 65535 or not args.model.strip()
            or not args.model.isprintable() or len(args.model.encode()) > 256):
        parser.error('Invalid local model or port')
    plan = sys.stdin.buffer.read(65537)
    if len(plan) > 65536:
        parser.error('Plan exceeds 64 KiB')
    repo = args.repo.resolve(strict=True)

    def preview(*options):
        return json.loads(subprocess.check_output([CLI, 'list-tasks', '--repo', repo, *options],
                                                  input=plan, timeout=15))

    with open('/dev/tty', 'rb', buffering=0) as keyboard, open('/dev/tty', 'w') as display:
        def ask(prompt):
            termios.tcflush(keyboard, termios.TCIFLUSH)
            print(prompt, file=display, end='', flush=True)
            line = keyboard.readline(300)
            if not line.endswith(b'\n'):
                raise SystemExit('Cancelled')
            return line[:-1].decode('ascii')

        listing = preview()
        pair = listing['integration']
        if pair and not args.verify_pair:
            raise SystemExit('This plan requires --verify-pair')
        print('Commit', listing['base'], file=display)
        names = {t['name']: t['symbol'] for t in listing['tasks'] if not pair or t['name'] in pair}
        for name, symbol in names.items():
            print(name, symbol, file=display)
        selected = ask('Two task names: ' if args.verify_pair else 'Task name: ').split()
        if (len(selected) != (2 if args.verify_pair else 1) or len(set(selected)) != len(selected)
                or not all(name in names for name in selected)):
            raise SystemExit('Expected distinct listed task names')
        for name in selected:
            link = preview('--locate', name)['candidate']
            print(f"{name}  {link['file']}:{link['definition_line']}  {link['test']}:{link['assertion_line']}", file=display)
        action = 'repair ' + ' '.join(selected)
        print(f'Run isolated tests and send public inputs to {ascii(args.model)} on loopback port {args.port}.', file=display)
        if ask(f'Type {action}: ') != action:
            raise SystemExit('Cancelled')

    command = [CLI, '--json', 'repair', selected[0], '--plan-stdin', '--repo', repo,
               '--model=' + args.model, '--port', str(args.port), '--attempts', '2', '--timeout-secs', '45']
    if args.verify_pair:
        command.extend(['--also', selected[1], '--verify-pair'])
        if pair:
            command.append('--preflight-integration')
    # Keep the child in the foreground group so Ctrl+C also reaches the ledger owner.
    with subprocess.Popen(command, stdin=subprocess.PIPE) as child:
        try:
            child.communicate(plan)
        except KeyboardInterrupt:
            child.send_signal(signal.SIGINT)
            child.stdin.close()
            child.wait()
            return 130
        return child.returncode


if __name__ == '__main__':
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
    except (OSError, ValueError, subprocess.SubprocessError, termios.error):
        sys.exit('Unable to preview or start the selected repair')
