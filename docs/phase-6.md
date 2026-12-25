# Phase 6 control center

## Acceptance criteria

- Reconstruct the same run tree, states and usage as a live snapshot at each recorded event boundary, including after restart. Repeating a replay leaves the journal unchanged.
- Show active runs and active children, reported input and output, cached input as a subset, missing or invalid usage and unpriced calls. A live view must follow newly appended events.
- Show project-scoped queue items awaiting human review separately from ledger-wide runs. Keep review display-only. Use synthetic inputs offline without external assets or services.

## Try run replay

[Set up the CLI](../README.md#set-up-the-cli) first. In the [ledger example](../README.md#try-the-ledger-without-a-model), run the following commands before unsetting CATD_DB.

~~~bash
catd status --at 0
catd status --at 3 --json
catd status --at 4
catd status
~~~

Expect an empty snapshot, then two active runs with 1,200 input tokens including 400 cached and 80 output tokens, then only the parent active, then no active runs. The inclusive bound is a run event sequence from the same ledger. A bound beyond the latest event includes everything recorded so far and can change as new events arrive. Replay excludes legacy runs without a recorded start. Live status still includes them. Each query aggregates the prefix again. This first step covers run replay only. Queue events use a separate sequence.

## Inspect escalations

Use a fresh demo ledger and an existing project directory. Two expired attempts produce one review entry.

~~~bash
(
  set -eu
  export CATD_DB="$(mktemp -d)/demo.sqlite3"
  demo_queue() { catd queue --project . "$@"; }
  demo_queue add example 'Synthetic lookup' --due 0
  demo_queue tick --now 0
  demo_queue tick --now 30
  demo_queue tick --now 60
  demo_queue reviews --limit 1
  demo_queue reviews --after 4
)
~~~

The first page contains event ID example, attempt 2 and queue sequence 4. The second is empty. Resume with the last returned queue sequence for this project and ledger. Other projects can cause gaps. Pages default to 100 entries and accept limits from 1 to 1,000. Review is terminal. Reading this history grants no approval and leaves jobs unchanged. Only the event ID, attempt and sequence are shown. Keep event IDs free of sensitive content.

## Watch a local run tree

Use the same demo ledger in two terminals. In the first, start a short watch after starting the parent and child. In the second, finish the child during the watch. The next snapshot should show one active run and zero active children. Each snapshot reads both sections in one SQLite transaction, released before printing or waiting.

~~~bash
catd dashboard --project . --frames 10
~~~

One frame is the default. Request up to 60 frames with a one-second pause between them. Add --json for one JSON object per line. The tree and usage cover the **whole ledger**, including run labels. Only the review list is scoped to the selected project. Keep output private. Runs count as active until finished. Cached tokens are included in input. Unknown usage and unpriced calls remain separate.

This terminal view aggregates history on every refresh. It refuses ledgers above 500 runs and shows the first 20 escalations with a continuation hint. Replace DB and PROJECT in the hint with the same ledger file and project directory, quoting each path. Use status and queue reviews for larger histories. Indentation stops at depth 12 and parent IDs remain visible. No approvals or external actions are available.

## Offline acceptance

On macOS, main at 9026bbd passed 95 Rust tests, 19 Python checks and the release build with 96.27% Rust line coverage. All 11 synthetic snapshots matched in both replay directions. A three-frame watch observed a child finish and a project escalation, then matched the unchanged snapshot. With 21 reviews, following the printed command retrieved the remaining entry. The shipped interface is terminal and JSON only. The graphical prototype remains separate.
