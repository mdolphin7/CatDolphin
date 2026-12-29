# Phase 31 · Inspect recent repair experience

## Acceptance criteria

- Opt in per reviewed batch. Record only the last four delivered, non-interrupted batches in completion order, including partial failures. Leave all other runs and default behavior unchanged.
- Keep a private project namespace and a bounded reference list. Store no project path, task names, files, prompts, tests or patches in experience. Recompute verification and retry counts and usage from ledger children without counting cached input twice or pricing unknown calls.
- Commit membership and parent completion atomically. Check concurrent writers, failed writes, restart, invalid references, isolation, clearing and old ledgers. Never use history for permissions or model input.
- Compare identical synthetic runs with and without collection on both offline models. Confirm that outcomes, usage, retries and reviewed patches match and measure elapsed time.

## Try it

Use a disposable, trusted project with an [external reviewed plan](phase-20.md). Opt in separately on each [batch](phase-24.md). All three commands below use the same local ledger.

~~~bash
catd --db ./trial.sqlite repair rollover --also steps --record-experience --plan-stdin --repo ./fixture --model candidate --port 18153 < reviewed.json
catd --db ./trial.sqlite experience --repo ./fixture
catd --db ./trial.sqlite experience --repo ./fixture --clear
~~~

The JSON summary lists the four most recently completed opted-in batches, newest first. It combines all models and revisions in that window. Counts apply to tasks. A task that verified after one or more retries contributes once to recovered_after_retry. A task that still failed after retries contributes once to failed_after_retry. A failure before model dispatch contributes to failed_without_call. Retries count calls beyond the first per task, including attempts without usage. Cached input is included in input. Check unreported_calls and unpriced_calls before interpreting known costs.

A delivered report with failed tasks counts even though the command exits unsuccessfully. Cancellation, a stale revision or failed delivery adds no entry. An interrupted batch's calls remain in the ordinary ledger. An in-flight report may still reach stdout after Ctrl-C. The final cancellation check runs under the database write lock immediately before commit. Clearing removes the project reference list, leaving run accounting and ordinary notes intact. A batch still in progress can add its entry after a clear. The summary has no effect on prompts, model selection or execution rights.

The project key uses a digest of the canonical directory path. Moving the directory changes scope and reusing its old location shares the previous scope. Clear before reusing a path. The existing notes table stores only batch IDs, expected task counts and a checksum against accidental mix-ups. Protect the local database. The checksum does not authenticate it. If recording fails after output, the command reports an error and the report may already have reached stdout. Inspect the ledger before rerunning.

## Offline check

Two four-task synthetic batches used four attempts, 1,024 completion tokens and 45 seconds per task. Collection preserved all verified patches, attempt outcomes, retries and reported usage on both models. No manual corrections were made. These single runs include inference, sandbox checks and the final revision check. The report timer ends before output and parent completion, so it excludes the history write.

| Batch | Model | Verified | Retries | Tokens | Off → on, seconds |
| --- | --- | --- | --- | --- | --- |
| Guard clauses | Qwen3-4B-Instruct-2507 | 4/4 | 4 | 2,494 | 5.69 → 5.70 |
| Guard clauses | Qwen3-1.7B | 0/4 | 12 | 5,604 | 4.13 → 4.16 |
| Separate cases | Qwen3-4B-Instruct-2507 | 4/4 | 2 | 1,896 | 4.60 → 4.64 |
| Separate cases | Qwen3-1.7B | 1/4 | 11 | 5,293 | 4.38 → 4.38 |

To see which recent batches account for retries and usage, [inspect experience by batch](phase-69.md).
