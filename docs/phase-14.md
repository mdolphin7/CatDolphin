# Phase 14 · Progress and interruption

## Acceptance criteria

- Publish one ordered receipt per processed event. Preserve whole-batch validation and the existing single-array default.
- Interrupt a paced local batch between decisions. Verify that committed work remains, pending items have no decision, and a peer can complete while the batch waits.
- Recheck policy per event. Retry after interruption without duplicate runs or usage. Bound pacing, output and concurrent tasks.
- Expose progress and a scoped stop action in the local workbench. Confirm the outcome before showing a terminal state. Never accept a process ID, executable or command from a client.

## Try the CLI stream

Follow [CLI setup](../README.md#set-up-the-cli). Run this POSIX example with a disposable ledger. Press Ctrl+C after the first receipt to stop before the second event. Leave the terminal open to inspect the result.

~~~bash
demo=$(mktemp -d)
export CATD_DB="$demo/ledger"
catd policy --project "$demo" report --limit 3
catd batch --project "$demo" --stream-ms 5000 <<'JSON'
[
  {"id":"check_1","kind":"progress_summary","values":[25]},
  {"id":"check_2","kind":"progress_summary","values":[25,70]}
]
JSON
catd status
unset CATD_DB
~~~

The optional interval is 1–5,000 milliseconds. It simulates arrivals after the first event. Each output line is one [batch receipt](phase-12.md). Interruption exits unsuccessfully and stops scheduling further events. An event already in progress can commit. If output is interrupted, check decisions and replay the same IDs against the same ledger. No transaction stays open during the wait. This first increment covers the CLI only.
