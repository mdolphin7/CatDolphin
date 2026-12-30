"""Measure two independent, single-question chat sessions on one synthetic fixture."""
import json
import subprocess
import time


def rejection(stderr):
    # Retain host categories only. Never echo diagnostics from the provider.
    for marker, reason in [('each available side', 'missing_side'), ('not observed', 'unseen'),
                           ('expected 1 to 8 citations', 'citation_count'), ('invalid model action', 'protocol'),
                           ('incomplete model choice', 'incomplete'), ('budget exhausted', 'budget'),
                           ('line outside the file', 'range')]:
        if marker in stderr:
            return reason
    return 'other'


def paired(args, binary, root, options, question, indices, assess):
    results = {}
    for mode in ('full', 'selected'):
        cli = [binary, '--json', '--db', root/mode]
        command = cli + ['chat', *options, '--model=' + args.model, '--port', str(args.port)]
        prefix = '/rows ' + ','.join(map(str, indices)) + ' ' if mode == 'selected' else ''
        start = time.monotonic()
        out = subprocess.run(command, input=prefix+question+'\n', text=True, capture_output=True, timeout=60)
        elapsed = round(time.monotonic()-start, 3)
        status = json.loads(subprocess.check_output(cli+['status'], stderr=subprocess.DEVNULL, timeout=6))
        usage = status['totals']
        calls = usage['calls'] + usage['unreported_calls']
        if status['active'] or len(status['runs']) != 1 or not calls:
            raise ValueError('incomplete chat run')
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
                    or receipt['usage'] != usage
                    or receipt.get('selected_rows') != (indices if prefix else None)):
                raise ValueError('mismatched chat receipt')
            result.update(assess(receipt))
        results[mode] = result
    return results
