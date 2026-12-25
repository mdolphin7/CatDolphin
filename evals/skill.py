"""Opt-in synthetic comparison against a trusted offline loopback model."""
import argparse
import json
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

FIELD = 'workers'
POSITIONS = (1, 2, 4, 6, 7, 8, 9, 10, 14, 17, 21, 30)
CONTROLS = ('workers = 7\nworkers = 8', 'workers = many', 'workers: 31', 'old_workers = 2')


def compare(binary, model, port):
    endpoint = ['--model', model, '--port', str(port)]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        cli = [str(Path(binary).resolve()), '--json']

        def run(db, args, data='', allow_miss=False):
            start = time.monotonic()
            proc = subprocess.run(cli + ['--db', db] + args, cwd=root, input=data.encode(),
                                  capture_output=True, timeout=60)
            elapsed = time.monotonic() - start
            if proc.returncode:
                # Only known model-quality rejections count as corrections.
                if allow_miss and proc.returncode == 1 and proc.stderr.strip() in (
                        b'catd: empty answer', b'catd: expected 1 to 8 citations',
                        b'catd: step budget exhausted', b'catd: citation was not observed',
                        b'catd: answer is absent from the cited excerpts'):
                    return {}, elapsed
                raise RuntimeError(f'{args[0]} failed with exit code {proc.returncode}')
            return json.loads(proc.stdout), elapsed

        def totals(db):
            status = run(db, ['status'])[0]
            usage = status['totals']
            if status['active'] or usage['unreported_calls'] or not usage['calls']:
                raise RuntimeError('incomplete usage or unfinished runs')
            return usage

        training = json.dumps([f'{FIELD} = {n}' for n in (2, 5, 13)])
        receipt, setup = run('skill.db', ['teach', FIELD, '--project', '.', *endpoint], training)
        if receipt.get('learned') is not True:
            raise RuntimeError('training did not promote a rule')
        initial = totals('skill.db')
        replay = ['skill', 'run', FIELD, '--project', '.']
        question = f'What is {FIELD}? Return only the exact value in text and cite its line.'
        ask = ['ask', question, '--verbatim', '--file', 'input', '--timeout-secs', '45', *endpoint]
        rows = []
        for i, line in enumerate(POSITIONS):
            value = str(251 + i * 13)
            excerpt = f'{FIELD} = {value}'
            source = 'old_workers = 8\n' * (line - 1) + excerpt + '\nmax_workers = 92\n'
            (root / 'input').write_bytes(source.encode())
            answer, direct_s = run('ask.db', ask, allow_miss=True)
            result, replay_s = run('skill.db', replay, source)
            evidence = dict(line=line, excerpt=excerpt)
            rows.append(dict(line=line, direct_s=direct_s, replay_s=replay_s,
                             direct=answer.get('text') == value and answer.get('evidence') == [evidence],
                             replay=result.get('hit') == dict(evidence, answer=value)))
        abstained = sum(run('skill.db', replay, text)[0] == {'hit': None} for text in CONTROLS)
        direct = totals('ask.db')
        if totals('skill.db') != initial:
            raise RuntimeError('reuse changed model accounting')
        misses = sum(not row['direct'] for row in rows)
        failures = sum(not row['replay'] for row in rows)
        return dict(model=model, rows=rows, abstained=abstained, setup_s=setup,
                    training_tokens=initial['input'] + initial['output'],
                    direct_tokens=direct['input'] + direct['output'],
                    direct_median_s=statistics.median(row['direct_s'] for row in rows),
                    replay_median_s=statistics.median(row['replay_s'] for row in rows),
                    direct_corrections=misses, replay_corrections=failures,
                    passed=failures == 0 and abstained == len(CONTROLS) and misses > 1)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', default='target/release/catd')
    parser.add_argument('--model', required=True)
    parser.add_argument('--port', type=int, required=True)
    args = parser.parse_args()
    report = compare(args.binary, args.model, args.port)
    print(json.dumps(report))
    raise SystemExit(0 if report['passed'] else 1)
