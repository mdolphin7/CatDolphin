# Measure two-stage repairs end to end

Build the release CLI on macOS or Linux with a working [sandbox](repair.md).
Start a trusted offline model on loopback. Run from the checkout with its alias and port.

~~~bash
python3 -B -m evals.pipelines --model candidate --port 18153
~~~

This runs four disposable projects. Each contains 100 unrelated modules, two
faulty functions sharing a policy and separate public and independent tests.
A private caller feeds the first function's result into the second. The hidden
integration suite checks six inputs, including transitions such as the first
billable unit after a free allowance. Each task has four attempts, 45 seconds
and 1,024 output tokens. The command changes no user checkout or retry policy.

Read `delivered` for the number of complete workflows. A delivery requires two
verified repairs, passing integration, a successful exit and the exact combined
patch. The evaluator checks the pinned commit and ledger, then discards the
fixture and patch. A recovered task passed after a retry. A skipped integration
means an individual repair failed. Two individual successes can still fail
integration.

The `per_delivery` averages include work spent on failures. They are null when
nothing passed or measurement is incomplete, including missing or invalid
usage. Reported tokens count cached input once. Seconds cover CLI execution
and reconciliation, excluding project creation and model startup.

## Local observations

| Offline model | Individual passes | Deliveries | Calls | Tokens | Seconds | Tokens per delivery |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 7/8 | 3/4 | 15 | 4,170 | 13.76 | 1,390 |
| Qwen3 1.7B | 3/8 | 0/4 | 23 | 6,988 | 8.45 | Unknown |

These runs used seed 42 and temperature zero with no manual corrections. On two
additional fare and inventory workflows, 4B delivered one pair with 3,267 total
tokens and 1.7B delivered none with 2,982 tokens. The small samples do not
predict performance on arbitrary repositories.
