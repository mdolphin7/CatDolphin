# Phase 6 control center

## Acceptance criteria

- Reconstruct the same run tree, states and usage as a live snapshot at each recorded event boundary, including after restart. Repeating a replay leaves the journal unchanged.
- Show active runs and active children, reported input and output, cached input as a subset, missing or invalid usage and unpriced calls. A live view must follow newly appended events.
- Show project-scoped queue items awaiting human review separately from ledger-wide runs. Keep review display-only. Use synthetic inputs offline without external assets or services.

## Try run replay

In the [ledger example](../README.md#try-the-ledger-without-a-model), run the following commands before unsetting CATD_DB.

~~~bash
catd status --at 0
catd status --at 3 --json
catd status --at 4
catd status
~~~

Expect an empty snapshot, then two active runs with 1,200 input tokens including 400 cached and 80 output tokens, then only the parent active, then no active runs. The inclusive bound is a run event sequence from the same ledger. A bound beyond the latest event includes everything recorded so far and can change as new events arrive. Replay excludes legacy runs without a recorded start. Live status still includes them. Each query aggregates the prefix again. This first step covers run replay only. Queue events use a separate sequence.
