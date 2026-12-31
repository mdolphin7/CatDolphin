# Phase 44 · Review a combined repair patch

Use [pair verification](phase-43.md) with two explicitly approved tasks in one synthetic module. Save stdout privately outside the checkout. After a successful exit, inspect the base commit and the top-level `combined_patch` in the JSON report. This unified diff contains both replacements against the reviewed original. Use it for review even when the two individual proposals overlap.

For example, to print the combined diff from a successful report with jq installed, run the following command locally.

~~~bash
jq -ej 'select(.integration == "passed") | .combined_patch | strings' pair.json
~~~

Each child still reports its own proposal and verification counts. The host derives the combined diff from the tested bytes after both replay orders agree and all four suites pass. It merges overlapping or touching context ranges and omits the gap between disjoint ranges. It replays the result in a fresh temporary directory and checks byte equality before the final HEAD check. This step needs no model calls and runs no further project code.

No combined diff is provided for ordinary batches, skipped or unsuccessful checks, or older reports. Wait for a successful exit before using the report. Cancellation stops a blocked writer, but bytes already sent cannot be recalled. Discard output on interruption or nonzero exit. Exported patches contain source and are not authenticated. The offline task viewer continues to hide patches. The checkout stays unchanged.

## Offline comparison

Each row summarizes four synthetic batches with two distinct functions, including two compatible cases and two contradictory cases. A second set of tasks changed names, order and positions. Each project included 100 unrelated modules. Each task allowed four attempts, 1,024 completion tokens and 45 seconds. Each row used eight calls, no retries and no manual edits.

| Model | Positions | Tokens before and after | Total seconds before → after |
| --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Nearby | 1,946 | 7.97 → 8.21 |
| Qwen3-1.7B | Nearby | 1,982 | 6.90 → 7.06 |
| Qwen3-4B-Instruct-2507 | Distant | 2,138 | 8.18 → 8.13 |
| Qwen3-1.7B | Distant | 2,174 | 6.82 → 7.04 |

All eight compatible pairs produced diffs that replayed on disposable copies. Concatenating the separate proposals had failed for all four compatible nearby pairs. All eight contradictory pairs withheld the combined diff. Individual patch texts, verdicts and usage matched the previous runs. Timings exclude model startup and include local verification.
