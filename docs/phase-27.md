# Phase 27 · Verify repairs through downstream modules

## Acceptance criteria

- Allow an operator to name up to four additional Python modules per reviewed task. Resolve exact non-executable regular files at the pinned commit, at most 16 KiB each. Reject invalid, duplicate or overlapping inputs. Never infer execution privileges from lookup.
- Stage the modules only with the independent suite. Require all declared modules to load in both baseline and candidate runs. Preserve sandbox limits, test identities, the authorized function, complete usage and the final revision check.
- Reproduce a repair that passes visible checks and fails downstream, then verify a correction within the original budget. Keep private inputs and diagnostics out of prompts and receipts. Check dirty files, old plans, missing imports, cancellation and batch isolation.
- Compare fixed-budget offline runs against separate synthetic cases and record success, retries, tokens, elapsed time and manual corrections.

## Run a downstream check

In a trusted synthetic checkout, a direct test exercises next_hour. A rate module calls next_hour and a cart module calls the rate module. The independent suite imports the cart and checks the resulting charge. Add this task to the external [reviewed plan](phase-20.md) after reviewing all five files at the same commit.

~~~json
{
  "name": "rollover",
  "symbol": "next_hour",
  "goal": "Advance the hour and wrap at midnight",
  "file": "hour.py",
  "test": "test_hour.py",
  "holdout": "private_hour.py",
  "holdout_modules": ["private_lib/rate.py", "private_lib/cart.py"]
}
~~~

~~~bash
catd --json repair rollover --plan-stdin --repo ./fixture --model candidate --port 18153 < reviewed.json
~~~

Omitting holdout_modules preserves the original two-file staging for each suite. Supply every extra module explicitly, including package initializers if needed. Paths use ASCII Python identifiers with a .py suffix. The plan checks names case-insensitively and treats a leading src directory and package initializer spelling as aliases. A dependency cannot overlap any task's source, visible test or independent suite. Each task has its own list. Keep private material out of the visible files and goal.

A separate disposable sandbox receives the pinned source, independent test and authorized modules. Every declared module must appear in the loaded files after each run. This checks imports only. The operator must ensure that assertions exercise the intended behavior. Only a generic independent failure signal can reach the model. No extra execution is authorized by [caller discovery](phase-26.md). The patch still changes just one return line in the selected function.

## Offline verification

A scripted repair returned zero for every hour. It passed the midnight example but failed the cart assertion for an ordinary hour. The second attempt wrapped the hour modulo 24 and passed both suites. Omitting module authorization stopped the run before inference.

A separate paired trial covered rental rounding, lane wraparound, shelf overflow and capped rewards. The control checked outputs directly. The downstream suite checked equivalent values through two modules. Both used four attempts, 1,024 completion tokens and 45 seconds per task with no manual corrections. Patches, outcomes and token usage matched between modes. No checkout changed.

| Model | Verified | Retries | Tokens | Direct | Downstream |
| --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 4/4 | 2 | 1,489 | 4.36 s | 4.54 s |
| Qwen3-1.7B | 1/4 | 9 | 3,928 | 3.72 s | 3.83 s |

These small trials measure compatibility with downstream checks. They do not establish improved model accuracy.
