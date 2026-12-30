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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--verify-pair', action='store_true', help='Verify two repairs together')
    mode.add_argument('--batch', action='store_true', help='Choose 2-8 independent repairs by number')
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
        choices = {}
        for task in listing['tasks']:
            name = task['name']
            if pair and name not in pair:
                continue
            key = str(len(choices) + 1)
            choices[key] = name
            print(f'{key}. {name}', task['symbol'], file=display)
        if args.batch:
            if len(choices) < 2:
                raise SystemExit('A batch requires at least two listed tasks')
            print('Choose 2-8 independent repairs in order. Patches stay separate.', file=display)
            keys = ask('Task numbers: ').split()
            valid_count = 2 <= len(keys) <= 8
        else:
            print('Enter listed names or numbers. Use one format throughout.', file=display)
            keys = ask('Two task names: ' if args.verify_pair else 'Task name: ').split()
            valid_count = len(keys) == (2 if args.verify_pair else 1)
        # Reviewed identifiers never start with a digit. Keep each selection in one format.
        if not args.batch and all(k in choices.values() for k in keys):
            choices = {name: name for name in choices.values()}
        if not valid_count or len(set(keys)) != len(keys) or not all(k in choices for k in keys):
            raise SystemExit('Expected distinct listed tasks')
        selected = [choices[k] for k in keys]
        for key, name in zip(keys, selected):
            link = preview('--locate', name)['candidate']
            label = name if key == name else f'{key}. {name}'
            print(f"{label}  {link['file']}:{link['definition_line']}  {link['test']}:{link['assertion_line']}", file=display)
        action = ('batch ' if args.batch else 'repair ') + ' '.join(keys)
        print(f'Run isolated tests and send public inputs to {ascii(args.model)} on loopback port {args.port}.', file=display)
        if ask(f'Type {action}: ') != action:
            raise SystemExit('Cancelled')

    command = [CLI, '--json', 'repair', selected[0], '--plan-stdin', '--review-patch', '--repo', repo,
               '--model=' + args.model, '--port', str(args.port), '--attempts', '2', '--timeout-secs', '45']
    for name in selected[1:]:
        command.extend(['--also', name])
    if args.verify_pair:
        command.append('--verify-pair')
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
