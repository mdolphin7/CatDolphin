# Measure model fallback after a local rule fails

Use the [offline reuse setup](phase-80.md) and run from the checkout.

~~~bash
python3 -B -m evals.reuse --model candidate --port 18153 --fallback
~~~

The control gives the model four attempts and 45 seconds per target. The trial
first qualifies the rule on two model repairs. It then runs one simulated local
proposal per target through the real sandbox, allowing ten seconds. Only when
both matching tasks pass and both counterexamples fail at the expected stages
does it retry the two failed targets with the same model. Each gets at most
three model calls, 35 seconds and 1,024 output tokens. Each stage starts from
the same commit and reviewed plan with a fresh ledger. No private diagnostics
are passed to the model. Ordinary repairs and the default probe are unchanged.

Read the four outcomes in order for parcel, storage, minimum charge and peak
surcharge. Each shows whether both arms passed (kept), only the control passed
(lost), only the trial passed (gained), or neither passed (missed). Any loss
marks a regression even if gains offset it. A null fallback means the comparison
did not run. Incomplete fallback evidence suppresses outcomes and token delta.

The token delta subtracts control usage from seed plus fallback usage. Trial
time includes qualification, the local server lifetime and verification.
Top-level totals cover the entire experiment, including the control. Only the
elapsed total includes shared project setup and cleanup. Model counts exclude
simulated calls. The probe reports those attempts separately.

## Observed trade-off

| Model | Verified targets | Model calls | Model tokens | Seconds | Both arms combined |
| --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 3/4 → 3/4 | 10 → 9 | 2,922 → 2,519 | 6.48 → 8.79 | 5,441 tokens |
| Qwen3 1.7B | 3/4 → 3/4 | 10 → 9 | 2,938 → 2,523 | 4.92 → 7.45 | 5,461 tokens |

Both models missed the peak surcharge in both arms. A separate project with
an upper limit kept three passes for each model and also took longer. Runs
used seed 42 and temperature zero with no manual corrections. The local rule
is simulated. These results do not establish production savings or enable a
policy. Omitting the flag removes the fallback stage.

To preserve all four model attempts on different contracts, see the [exact-match experiment](phase-82.md).
