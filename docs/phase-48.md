# Phase 48 · Measure duplicate retry compaction

Run this optional comparison with the release CLI, a working [repair sandbox](repair.md) and a trusted offline model listening on loopback. Keep the model and its settings fixed throughout.

~~~bash
python3 -B -m evals.compact --model candidate --port 18153
~~~

The evaluator freezes one synthetic project and one reviewed plan. It runs eight tasks twice with fresh ledgers, first normally and then with `--compact-repeats`. Each task has four attempts, a 1,024-token output budget and 45 seconds. Separate downstream tests check inputs 0 through 55. Only the temporary ledgers receive experience records. The report excludes prompts, source text and patches.

## What changes

The experimental flag requires a [reviewed batch](phase-24.md). After the host confirms that a candidate patch already failed, it checks whether the reply text exactly matches the immediately preceding assistant reply. If another attempt is available, the next prompt retains one copy of the reply and the original diagnostic, with an updated count. Nonconsecutive repeats, different formatting and invalid edits retain normal history. A repeated attempt still consumes its call and tokens. No check or budget is relaxed.

Only opted-in batch reports include `compacted_retries`. It counts retry prompts prepared after folding a duplicate. It does not count the number of calls saved. Omitting the flag restores ordinary behavior. No model or project automatically opts in.

## Reading the comparison

- `same_results` compares the ordered attempt outcomes and full individual verification receipts, including patch text, in memory. Observations do not prove identical behavior on other tasks.
- `paired_tokens_saved` subtracts the experimental run from the control. It can be negative or accompany a regression. Incomplete accounting yields null. Cached input is included once.
- `total_reported_tokens` includes both runs. Check each batch for calls, retries, verified names, per-task costs, elapsed seconds and missing usage.
- `observed_savings` requires complete measurements, a control success, matching results, at least one compacted retry, fewer tokens overall and no increase in any task's calls or tokens. A lost success blocks the decision even when another task improves. Nothing is enabled by the evaluator.

## Offline results

Four previously unused guarded functions produced no compacted retries on either model. The final comparison kept all four and added four short functions to cover the shape seen in the [workflow trial](phase-47.md). Both runs used greedy decoding, seed 42 and a 4,096-token context. No manual corrections were made.

| Model | Verified in each | Calls / retries in each | Folded | Tokens control → compact | Both runs | Seconds control → compact |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 5/8 | 19 / 11 | 2 | 5,970 → 5,854 | 11,824 | 12.45 → 11.63 |
| Qwen3-1.7B | 2/8 | 26 / 18 | 4 | 8,322 → 8,132 | 16,454 | 7.35 → 7.22 |

Both models retained the same attempt outcomes and successful receipts. All savings came from tasks that still failed. The two paired comparisons used 28,278 tokens in total. An earlier eight-task run matched all counts and used another 28,278 tokens. Including the initial four-task pilot, the local evaluator runs used 73,058 tokens. A scripted check retained a fourth-attempt recovery and rejected a variant that lost it. These small samples show no improvement in success rate or retry count. The flag remains off by default.
