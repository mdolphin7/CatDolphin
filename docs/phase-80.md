# Test a repair rule against new tasks

Use a trusted offline model on loopback with the release CLI and the
[repair sandbox](repair.md). Run from the checkout.

~~~bash
python3 -B -m evals.reuse --model candidate --port 18153
~~~

The experiment creates one disposable project and freezes six reviewed tasks
at one commit. Each model task has four attempts, 45 seconds and 1,024 output
tokens. Two seed repairs must pass independent tests and match a fixed catalog
of conditional expressions that subtract an allowance and stop at zero.
Recognition retains one boolean. The experiment discards seed receipts before
running the model on four new tasks with their original prompts.

If the seeds qualify and both batches have complete evidence, a temporary
loopback fixture supplies one candidate per new task to the same sandboxed
CLI. Each candidate uses the target's public identifier with a fixed rule.
No seed text is inserted. The probe uses a separate ledger, with no model
fallback or automatic activation. All temporary state expires on exit.

Read `probe.expected` for the four required outcomes. Two matching tasks must
pass. A minimum charge of one must reject the rule in the visible test. A
peak surcharge agrees on the public example and must reject the rule in the
independent suite. A null probe means qualification or measurement failed.

## Offline results

| Model | Real calls | Seed tokens | Control tokens | Model passes on new tasks | Total seconds |
| --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 14 | 1,068 | 2,922 | 3/4 | 13.68 |
| Qwen3 1.7B | 14 | 1,086 | 2,938 | 3/4 | 10.37 |

Both models qualified with temperature zero and seed 42. The probe produced
all four expected outcomes. A second isolated project with a different floor
and an upper limit also passed both positive and both negative checks. No
manual corrections were made. Total time includes probe execution. Model
usage includes failed attempts and excludes the fixture's synthetic counters.
This measures whether the rule transfers. It establishes no token savings.

To measure the cost of retrying rejected proposals with a real local model, see [fallback evaluation](phase-81.md).
