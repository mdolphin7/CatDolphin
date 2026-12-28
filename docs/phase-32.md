# Phase 32 · Evaluate retry limits from recorded runs

## Acceptance criteria

- Inspect only the selected project's existing repair window. For each observed attempt number report tasks reaching it, tasks verified there, and the observed successes, calls and measured usage beyond that limit.
- Follow event order within each child. Preserve final gaps, invalid counts, cached input and unknown prices. Exclude unrelated tasks, cancelled batches and pre-dispatch failures from per-attempt counts.
- Verify interleaved children, an actual fourth-attempt success, restart, project isolation and clearing. Compare replay with full and capped synthetic runs on both offline models.
- Never invoke a model during inspection or change execution, stored history, grants, prompts or budgets.

## Inspect a project

Use the same ledger and project as the [opted-in batches](phase-31.md).

~~~bash
catd --db ./trial.sqlite experience --repo ./fixture --retry-limits
~~~

The ordinary summary stays unchanged. With this flag, retry_limits adds one row per attempt number reached in the recent window. An empty array means no recorded calls. A row for attempts = 2 counts how many tasks reached a second call (reached) and how many verified on it (verified_here). The remaining fields describe what would have been omitted if each task stopped after two calls.

- lost_successes counts tasks verified only on a later call. Subtract it from succeeded to obtain the retained successes.
- skipped_calls includes calls without complete usage. skipped_reported_tokens sums measured input and output. Cached input is already included.
- skipped_usage preserves measured, unreported, invalid and unpriced counts. Treat the token figure as incomplete when unreported_calls is positive. Known cost omits unpriced calls.

The replay reads event order within each task. One missing terminal response can be reconstructed from the final usage gap. It refuses to assign multiple unlocated gaps to attempts. The result assumes earlier attempts are unchanged, mixes the models and revisions in the selected history, and makes no prediction beyond observed calls. No automatic budget change follows.

## Offline comparison

Four separate synthetic cases covered parking, credit, slot wraparound and packing. Each allowed 1,024 completion tokens and 45 seconds. No manual corrections were made. The four-attempt replay matched actual runs capped at one and three on both models, including task outcome prefixes, retained patches and reported usage.

| Model | Limit | Verified | Calls | Retries | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 1 | 2/4 | 4 | 0 | 1,131 | 3.65 |
| Qwen3-4B-Instruct-2507 | 3 | 3/4 | 8 | 4 | 2,628 | 5.62 |
| Qwen3-4B-Instruct-2507 | 4 | 3/4 | 9 | 5 | 3,075 | 6.07 |
| Qwen3-1.7B | 1 | 0/4 | 4 | 0 | 1,145 | 2.61 |
| Qwen3-1.7B | 3 | 0/4 | 12 | 8 | 4,078 | 3.91 |
| Qwen3-1.7B | 4 | 0/4 | 16 | 12 | 5,830 | 4.60 |

These single runs do not justify a universal three-attempt limit. In a separate scripted regression a fourth attempt was necessary for a verified repair. The replay correctly counted that success as lost at every lower limit.
