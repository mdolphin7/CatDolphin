# Phase 58 · Check whether a repair strategy transfers

Run this offline experiment with the release CLI, a working [repair sandbox](repair.md) and one trusted local model on loopback. Keep its alias and decoding settings fixed. The experiment creates two disposable synthetic checkouts. It makes up to 144 model calls and never changes the production repair policy.

~~~bash
python3 -B -m evals.transfer --model candidate --port 18153
~~~

## How to read the report

Each project starts with two seed repairs. At least one verified seed must use one of two recognized forms of integer ceiling division. Only a fixed sentence about nonzero remainders carries over. The evaluator never copies model text into another task. The second project qualifies independently.

Each project has four development tasks and four separate held-out tasks. Controls run with their original goals. Eligible projects repeat those tasks with the reminder. Each task gets four attempts, 1,024 output tokens and 45 seconds. Independent checks cover inputs 0 through 55 through a downstream wrapper. All arms use the same pinned checkout within a project and separate temporary ledgers.

- Check **lost** and **gained** in each comparison. Any observed loss sets **regression** even when the total number of successes stays constant. A task listed in **incomplete_tasks** in either batch is excluded from both lists. Other confirmed losses still count. Exhausting all attempts or all 1,024 output tokens with complete usage is a known failure. A null regression means there was insufficient evidence to rule out losses.
- **token_delta_with_seed** adds the project's seed tokens once to the two hinted batches and subtracts both controls. Positive values mean higher cost. Incomplete batches or skipped comparisons leave the project delta null.
- **reported_tokens** and **actual_calls** include all measured arms. Cached input counts once. Calls without usage count toward calls. Inspect **complete**, **invalid** and **unreported** before interpreting totals. Each batch also reports retries, repeated proposals, elapsed seconds and per-task calls and tokens.

## Offline observations

Greedy decoding with seed 42 and no manual corrections reproduced the previous pass sets and token counts. The challenge held-out tasks add a reserved seat, header byte, minimum charge or free allowance. The table counts verified tasks across development and held-out groups together. Token differences include qualification.

| Model | Standard control → hinted | Extra tokens | Challenge control → hinted | Extra tokens |
| --- | --- | ---: | --- | ---: |
| Qwen3-4B-Instruct-2507 | 8 → 8 | 355 | 5 → 5 | 1,611 |
| Qwen3-1.7B | 2 → 2 | 1,270 | 2 → 1 | 2,748 |

Both models lost header_blocks. The larger model gained subscriptions, hiding the loss in the total. Across both projects the larger model used 59 calls and 17,414 tokens. The smaller model used 120 calls and 38,810 tokens. The reminder stays disabled.
