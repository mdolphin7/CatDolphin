# Do explicit public facts help repairs?

With a release build and a trusted offline model already listening on loopback, run
a single comparison with `python3 -B -m evals.facts --model MODEL --port PORT`.

Each group uses one disposable synthetic checkout. Both arms run the same four
repairs on the same commit with separate temporary ledgers. Only the second
arm appends a public numeric setting from the fixture definition to each goal.
No setting is extracted from a file. The sandbox checks the public example and
an independent downstream caller. Each task gets four attempts, 1,024 output
tokens and 45 seconds. Neither arm receives manual corrections.

Inspect lost and gained names separately. Each arm lists per-task calls and
reported tokens plus batch retries, unchanged and repeated proposals and seconds.
Token deltas subtract control from explicit within each group. Incomplete pairs
omit unknown tasks from both lists and return a null delta. Check complete before
interpreting the experiment. Totals include both arms and both groups, excluding
model startup. Reported tokens can be partial.

| Offline model | Group | Verified | Calls | Reported tokens | Seconds |
| --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | Development | 3 → 3 | 8 → 8 | 2684 → 2759 | 5.52 → 5.57 |
| | Held | 1 → 0 | 13 → 16 | 4116 → 5262 | 7.87 → 9.55 |
| Qwen3 1.7B | Development | 0 → 1 | 16 → 13 | 5862 → 4762 | 4.55 → 4.17 |
| | Held | 1 → 1 | 14 → 14 | 4216 → 4413 | 4.58 → 4.93 |

At temperature zero and seed 42, the 4B run lost next_bay on the independent
set. The 1.7B run gained final_fare only in development. Both spent more on
held tasks. Keep facts opt-in through the existing goal. This experiment
changes no repair defaults or permissions.
