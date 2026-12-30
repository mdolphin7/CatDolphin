"""Compare full and explicitly scoped reviews of synthetic event migrations."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

from evals.experience import arguments
from evals.project import CLI, git


QUESTION = ('Does producer.emit still supply the key adapter.convert reads, and does its result supply '
            'the key consumer.display reads? Reply with only compatible, input mismatch, or output mismatch '
            'for the new version. Cite the changed lines in all three files before and after.')
CASES = ('compatible', 'input mismatch', 'output mismatch')
# Fixed fixture positions, including unchanged context and an unrelated metrics migration.
ROWS = {'adapter.py': (2, 4), 'consumer.py': (6, 8), 'producer.py': (14, 16)}


def fixture(repo, case):
    repo.mkdir()
    git(repo, 'init', '-q', '--template=')
    pins, expected = [], {}
    for version in (0, 1):
        sent, stored = ('topic', 'label') if version else ('kind', 'title')
        read = 'category' if version and case == 'input mismatch' else sent
        shown = 'caption' if version and case == 'output mismatch' else stored
        files = {
            'producer.py': f'def emit(value):\n    return {{"{sent}": value}}\n',
            'adapter.py': f'def convert(event):\n    return {{"{stored}": event["{read}"]}}\n',
            'consumer.py': f'def display(record):\n    return record["{shown}"]\n',
            'metrics.py': f'def track():\n    return "{sent}"\n',
            'test_private.py': f'# withheld marker {sent}\n',
        }
        for path, source in files.items():
            (repo/path).write_text(source)
        git(repo, 'add', '.')
        git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'contract')
        revision = git(repo, 'rev-parse', 'HEAD')
        pins.append(revision)
        for path, indices in ROWS.items():
            index = indices[version]
            expected[index] = dict(index=index, revision=revision, side=('before', 'after')[version],
                                   path=path, line=2, changed=True, text=files[path].splitlines(True)[1])
    (repo/'producer.py').write_text('# dirty marker\n')
    return pins, expected


def rejection(stderr):
    # Retain host categories only. Never echo diagnostics from the provider.
    for marker, reason in [('each available side', 'missing_side'), ('not observed', 'unseen'),
                           ('expected 1 to 8 citations', 'citation_count'), ('invalid model action', 'protocol'),
                           ('budget exhausted', 'budget'), ('line outside the file', 'range')]:
        if marker in stderr:
            return reason
    return 'other'


def score(receipt, case, expected):
    correct = receipt['text'].strip().lower() == case
    complete = all(row in receipt['evidence'] for row in expected.values())
    return dict(correct=correct, complete=complete, supported=correct and complete)


def trial(args, case, binary=CLI):
    with tempfile.TemporaryDirectory() as folder:
        repo = Path(folder).resolve()/'repo'
        (base, head), expected = fixture(repo, case)
        results = {}
        for mode in ('full', 'selected'):
            cli = [binary, '--json', '--db', repo.parent/mode]
            command = cli + ['chat', '--repo', repo, '--changes-since', base, '--expect-head', head,
                             '--model=' + args.model, '--port', str(args.port)]
            prefix = '/rows ' + ','.join(map(str, sorted(expected))) + ' ' if mode == 'selected' else ''
            start = time.monotonic()
            out = subprocess.run(command, input=prefix+QUESTION+'\n', text=True, capture_output=True, timeout=60)
            elapsed = round(time.monotonic()-start, 3)
            status = json.loads(subprocess.check_output(cli+['status'], stderr=subprocess.DEVNULL, timeout=6))
            usage = status['totals']
            calls = usage['calls'] + usage['unreported_calls']
            if status['active'] or len(status['runs']) != 1 or not calls:
                raise ValueError('incomplete review run')
            result = dict(seconds=elapsed, calls=calls, missing=usage['unreported_calls'],
                          tokens=None if usage['unreported_calls'] else usage['input']+usage['output'],
                          published=out.returncode == 0, correct=False, complete=False, supported=False)
            run = status['runs'][0]
            if out.returncode:
                if out.stdout or run['state'] != 'failed':
                    raise ValueError('unexpected failure state')
                result['rejection'] = rejection(out.stderr)
            else:
                receipt = json.loads(out.stdout)
                if (run['state'] != 'succeeded' or run['id'] != receipt['run_id']
                        or receipt['base'] != base or receipt['head'] != head or receipt['usage'] != usage
                        or receipt.get('selected_rows') != (sorted(expected) if prefix else None)):
                    raise ValueError('mismatched review receipt')
                result.update(score(receipt, case, expected))
            results[mode] = result
        if git(repo, 'rev-parse', 'HEAD') != head or (repo/'producer.py').read_text() != '# dirty marker\n':
            raise ValueError('fixture changed')
        return results


def run(args):
    return {case: trial(args, case) for case in CASES}


if __name__ == '__main__':
    args = arguments(__doc__)
    try:
        print(json.dumps(run(args)))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
        raise SystemExit(f'Review evaluation failed ({type(error).__name__})') from None
