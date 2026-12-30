# Verify local candidates in the exact reuse experiment

Use the [offline setup](phase-80.md) and a release build with the
[local rule](phase-83.md). Run from the checkout.

~~~bash
python3 -B -m evals.reuse --model candidate --port 18153 --exact
~~~

The disposable project declares plain integer inputs. Two independently
verified seed repairs must match the fixed subtraction rule. The model
control attempts all six targets. With complete evidence, the trial checks
four matching tasks using separate local CLI invocations. Each must exit
successfully before its receipt is used. The evaluator checks the pinned
commit, paths, verification counts and exact diff, replays the patch in a
temporary repository and reconciles the local runs with their ledger events.
A visible or independent test rejection stays failed. Unexpected errors or
output on failure abort the evaluation. The local ledger must show no calls.

The minimum charge and peak surcharge keep all four model attempts each.
Read the [outcome labels](phase-82.md) per task. Trial time and tokens include
seed qualification. Overall totals include the control. The default and
[fallback](phase-81.md) experiments still use simulated probes. This experiment
does not persist a skill, choose a provider or change normal repair behavior.

## Synthetic observations

| Model and project | Verified | Calls | Model tokens | Seconds |
| --- | --- | --- | --- | --- |
| Qwen3 1.7B original | 5/6 → 5/6 | 14 → 10 | 4,105 → 2,997 | 7.16 → 7.99 |
| Qwen3 1.7B held out | 4/6 → 5/6 | 16 → 10 | 4,719 → 2,997 | 6.76 → 7.91 |
| Qwen3 4B Instruct 2507 original | 5/6 → 5/6 | 14 → 10 | 4,043 → 2,953 | 10.18 → 10.19 |
| Qwen3 4B Instruct 2507 held out | 5/6 → 5/6 | 14 → 10 | 4,017 → 2,953 | 9.85 → 10.01 |

The second project replaced the four matching targets with new names and
allowances of 24, 25, 33 and 21. Both projects shared seeds and negative
controls. One run per model and project used temperature zero and seed 42,
without manual edits. Both models missed the peak surcharge. The trials
used fewer model tokens and took longer. These narrow samples cannot predict
performance on other repositories.
