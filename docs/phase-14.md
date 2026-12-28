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

The optional interval is 1–5,000 milliseconds. It simulates arrivals after the first event. Each output line is one [batch receipt](phase-12.md). Interruption exits unsuccessfully and stops scheduling further events. An event already in progress can commit. If output is interrupted, check decisions and replay the same IDs against the same ledger. No transaction stays open during the wait.

## Try the local workbench

Start the [workbench](phase-13.md). Choose **试用分步生成**, then **生成草稿**. Stop with **停止后续任务** after the first or second receipt. Wait at least two seconds and check that the count stays put. Submit again in the same tab with unchanged text and mode to finish the four drafts. Single-task mode remains the default.

The page validates all 2–8 lines before dispatching individual local requests two seconds apart. Stop only prevents later requests in this tab. The current request may still commit. If its receipt is missing, retry unchanged to reuse its ID. Reloading or submitting different input loses the resume position. Check history first. Only synthetic progress templates are supported.

## Offline checks

On macOS at 9722c9a, interrupting the CLI after one receipt left seven events undecided. Retrying after policy revocation preserved the first decision. One local SIGINT-to-exit measurement was 1.66 ms.

In a local browser trial, one stop at 2/4 and one resume produced four drafts and four history entries. An invalid second line added no entries. A single keyboard submission added one report. The first two draft requests took 9 and 11 ms, excluding the simulated interval. These trials used no model tokens.
