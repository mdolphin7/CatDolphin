# Which repairs recovered on retry?

Build the release CLI and start a trusted offline model on loopback. Run
a comparison with `python3 -B -m evals.recovery --model MODEL --port PORT`.

The ledger records usage and final state. First-attempt outcomes exist only
in the live batch report. This offline experiment joins both sources inside
four disposable synthetic projects. Each uses four repairs with the original
goals, four attempts, 45 seconds and 1,024 output tokens per task. No manual
corrections or changes to retry policy are involved.

Each row groups tasks by first outcome. In the verified row all successes
occurred on attempt one. Elsewhere verified counts recoveries. Tokens cover
all calls, including cached input once. Retry tokens cover only calls after
the first. Incomplete batches retain reported totals and gap counts with null
rows. They cannot support conclusions about retry cost.

| Model | Verified | Recovered | Calls | Retries | Repeated | Total tokens | Retry tokens | Batch seconds summed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 9/16 | 3 | 40 | 24 | 5 | 12601 | 8432 | 26.00 |
| Qwen3 1.7B | 2/16 | 1 | 59 | 43 | 21 | 19938 | 15730 | 19.37 |

With seed 42 and temperature zero, one visible test failure recovered on the
variant set after none recovered in the initial eight tasks. On eight separate
cases per model, retry tokens, retries and recoveries matched the ledger replay
at one attempt in all four batches. These observations do not predict future
success or justify stopping early.
