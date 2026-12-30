# Keep the full model budget for different contracts

For the current implementation see [Phase 84](phase-84.md). The simulated results below describe Phase 82.

With the [offline reuse setup](phase-80.md), run this from the checkout.

~~~bash
python3 -B -m evals.reuse --model candidate --port 18153 --exact
~~~

This experiment uses six new targets on the same frozen synthetic commit as
two seed repairs. Both seeds must pass independent verification and match the
subtraction rule. The evaluator checks each public fixture for a positive
integer setting, an unguarded subtraction of that identifier from x, and the
exact instruction to subtract it with a minimum result of zero. It reads no
hidden examples to select a route. This narrow check assumes reviewed fixture
metadata. It cannot establish that two real tasks have identical requirements.

Four matching tasks each get a single simulated local proposal through the
normal sandbox. The minimum charge and peak surcharge go directly to the
model with all four attempts, 45 seconds and 1,024 output tokens each. No
local proposal consumes their first attempt. A local rejection stays failed
and is included in the comparison. No patch is applied or rule activated.
The [fallback experiment](phase-81.md) remains a separate mode.

Read `exact.outcomes` in order for parcel, storage, day, night, minimum charge
and peak surcharge. A lost success marks a regression even if another task
improved. Incomplete evidence suppresses the comparison or its outcome and
token delta. Trial tokens include qualification and direct model requests.
The four simulated attempts are counted separately. Trial time includes the
local fixture server and verification. Top-level totals include both arms.

## Local comparison

| Offline model | Verified | Model calls | Model tokens | Seconds | Total tokens across both arms |
| --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 5/6 → 5/6 | 14 → 10 | 3,998 → 2,936 | 9.62 → 9.98 | 6,934 |
| Qwen3 1.7B | 5/6 → 5/6 | 14 → 10 | 4,032 → 2,952 | 7.08 → 8.02 | 6,984 |

Both models missed the peak surcharge. A separate project with a cap also
kept five passes per model. Runs used seed 42 and temperature zero without
manual corrections. Both trials took longer. In a scripted test, an additional
hidden requirement defeated an exact public match. The independent suite
rejected it and the evaluator reported the lost success. These observations
do not establish production savings.
