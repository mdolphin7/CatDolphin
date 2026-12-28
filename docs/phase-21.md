# Phase 21 · Avoid repeating failed repairs

- Within one pinned repair run, skip duplicate sandbox evaluations of identical patches that already failed. Keep every model response in the original attempt, time and usage budgets.
- Tell the model to change its approach without disclosing any independent assertions. Confirm that a distinct correction can still pass and that exhaustion publishes no patch.
- Compare the same synthetic tasks and models to Phase 20 and report any regressions or tradeoffs.

## Behavior and results

The [repair command](repair.md) remembers failed patch bytes only for the current invocation. Replies that produce the same patch after indentation normalization get a request for a different expression. The call is still accounted for and the attempt is spent. Distinct edits go through the original verification checks. This assumes deterministic trusted tests. A new invocation always starts fresh. On success the JSON receipt reports candidate_checks and holdout_checks separately. Each counts completed sandbox runs on proposed patches for that suite, excluding baseline runs.

With the same three [reviewed tasks](phase-20.md) and a four-attempt cap, Qwen3-1.7B had previously proposed the same faulty hour calculation four times. With duplicate feedback, a third attempt passed the independent suite. Group rounding still failed and the threshold repair passed. The smaller model improved from 1/3 to 2/3 in this trial, using eight calls and 2,297 reported tokens in 3.98 seconds. Qwen3-4B-Instruct-2507 retained 3/3 using five calls and 1,280 tokens in 3.84 seconds. Neither required manual corrections. These single runs do not establish a general speed or accuracy improvement.
