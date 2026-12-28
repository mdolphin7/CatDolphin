# Phase 25 · Explain repair retries

## Acceptance criteria

- Report one ordered outcome per dispatched call in a [reviewed batch](phase-24.md). Count calls with missing usage exactly once. Keep the single-task output and ledger schema unchanged.
- Verify that cancellation, timeout, selection failure and exhausted budgets preserve counts. Keep error text, failed edits and independent tests out of the trace.
- Measure retry feedback against separate synthetic cases under equal budgets. Keep existing prompts unless the change improves independent results without regressions.

## Reading a report

Each task has an attempt_outcomes array with zero to four entries. For example, ["visible_failed", "repeated", "verified"] counts three calls and two retries. The second call repeated a failed patch and skipped verification. Only the last call produced a receipt.

| Outcome | Meaning |
| --- | --- |
| invalid_edit | The reply failed the initial edit checks. Older reports include unchanged lines here. |
| unchanged | The [normalized return line](phase-50.md) matched the original. |
| rejected | The sandbox rejected the candidate. |
| repeated | The same patch already failed in this task. |
| visible_failed | The candidate failed visible tests. |
| independent_failed | The candidate passed visible tests and failed independent checks. |
| verified | Verification and the task revision check passed. |
| missing_usage | The model reply lacked required usage. |
| incomplete | Dispatch began but no completed evaluation was available. Check the task state, failure_reason and usage separately. |

Selection failures create no attempts. Running out of tokens before another call adds no entry. Each list length must match measured plus unreported calls. These codes appear only in the report.

## Offline check

Eight synthetic tasks covered rounding, thresholds, offsets, queues, billing, clamping, capped delays and wraparound. Each allowed four attempts, 1,024 completion tokens and 45 seconds. No manual corrections were made. The release CLI with traces matched prior verification counts and token totals. Qwen3-1.7B verified 2/8 in 27 calls, 7,973 tokens and 8.00 seconds. Eleven attempts had invalid edits and eight repeated failures. Qwen3-4B-Instruct-2507 verified 5/8 in 18 calls, 4,960 tokens and 10.86 seconds. Four attempts failed independent checks and four repeated failures.

A separate local experiment replaced feedback after repeated or independent failures with a reminder to check boundaries and use conditional expressions. The larger model gained one development case. On eight shifted cases both models retained exactly their prior successes (3/8 and 7/8) and retries (17 and 6). Token usage increased from 7,155 to 7,412 and from 3,651 to 3,794 respectively. Elapsed times changed from 7.89 to 8.28 seconds and 9.82 to 9.95 seconds, including a local relay for the variant. These are single runs. The reminder remains disabled.
