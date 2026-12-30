"""Compare exact answers and citation coverage across synthetic document snapshots."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

from evals.experience import arguments
from evals.paired_chat import paired
from evals.project import CLI


# The operator supplies these known global indices, including in the one-hop control.
CASES = {
    'direct': ([(2, 'Current project: Maple')], 'What is the current project?', 'Maple'),
    'incident': ([(21, 'Active alert: Harbor on build Juniper'), (82, 'Juniper is owned by Platform'),
                  (137, 'Platform runbook: pause rollout')],
                 'What action does the runbook specify for the active alert team?', 'pause rollout'),
    'shipment': ([(21, 'Open shipment: West'), (82, 'West team: Sycamore'),
                  (137, 'Sycamore guideline: manager approval')],
                 'Which guideline applies to the open shipment?', 'manager approval'),
}


def score(receipt, answer, expected):
    correct = receipt['text'].strip().lower() == answer.lower()
    selected = receipt.get('selected_rows')
    evidence = receipt['evidence']
    observed = receipt.get('observed_rows')
    if selected is not None:
        cited = {e['index'] for e in evidence}
        if (observed is None or selected != list(expected)
                or observed != [i for i in selected if i in observed]
                or not cited.issubset(observed) or receipt['uncited_rows'] != [i for i in selected if i not in cited]):
            raise ValueError('inconsistent document observations')
    complete = all((dict(row, index=i) if selected is not None else row) in evidence
                   for i, row in expected.items())
    return dict(correct=correct, complete=complete, supported=complete and correct,
                observed=len(observed) if selected is not None else None)


def trial(args, case, binary=CLI):
    records, question, answer = CASES[case]
    indices = dict(records)
    question += ' Reply with the exact phrase only. '
    question += 'Cite the project record.' if len(indices) == 1 else 'Cite all three supporting records.'
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        options, expected, snapshots = [], {}, {}
        for file in range(1, 4):
            offset = (file - 1) * 48
            lines = [indices.get(offset+k+1, f'Archived record {k}: status closed') for k in range(48)]
            data = '\n'.join(lines).encode()
            path = root/f'doc{file}.txt'
            path.write_bytes(data)
            snapshots[path] = data
            options.extend(['--file', path])
            for index, excerpt in records:
                if offset < index <= offset + 48:
                    expected[index] = dict(file=file, line=index-offset, excerpt=excerpt,
                                           source_sha256=hashlib.sha256(data).hexdigest())
        results = paired(args, binary, root, options, question, list(expected),
                         lambda receipt: score(receipt, answer, expected))
        if any(path.read_bytes() != data for path, data in snapshots.items()):
            raise ValueError('changed fixture')
        return results


def run(args):
    return {name: trial(args, name) for name in CASES}


if __name__ == '__main__':
    args = arguments(__doc__)
    try:
        print(json.dumps(run(args)))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
        raise SystemExit(f'Document evaluation failed ({type(error).__name__})') from None
