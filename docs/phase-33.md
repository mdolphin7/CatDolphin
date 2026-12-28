# Phase 33 · Check a proposed retry limit on separate tasks

## Acceptance criteria

- Generate a disposable synthetic project and freeze its plan before training. Bind the same project, revision, selected tasks, model, port, output and time budgets throughout. Keep independent suites and shared inputs isolated. Reject overlapping samples or changed inputs.
- Propose a smaller limit only with training successes, complete usage, retained successes and measured savings in [history replay](phase-32.md). Run a full control and a real capped batch on new tasks. Reject any lost success even when a different task improves. Include a regression that needs four attempts.
- Measure retries, calls, tokens, elapsed time and qualification cost separately from any observed savings. Report unknown usage explicitly. Do not activate, persist or grant authority to a candidate.

## Run the experiment

Use the release CLI, a working [repair sandbox](repair.md) and a trusted offline chat server. From the repository root run the following command with the server's local alias and port.

~~~bash
python3 -B -m evals.retry --model candidate --port 18153
~~~

The evaluator creates a temporary project with four training tasks and four separate validation tasks. Each function shares a policy module and has an independent downstream test that checks inputs 0 through 55. The same serialized plan, commit, model alias, port and per-task limits of 45 seconds and 1,024 completion tokens apply throughout. Keep the server and its settings fixed for the entire run. The evaluator cannot verify the weights behind a server alias.

Training allows four attempts. The candidate is the smallest lower limit that retains all observed training successes and would skip measured tokens. Training must have a verified success and complete usage. A separate full-budget control must also verify at least one task before the evaluator runs the same validation tasks at the candidate limit. Every batch uses a fresh ledger. No generated code runs outside the repair sandbox.

A lost success blocks the candidate even if a different task improves. A higher per-task call or token count also blocks it. An observed_gain requires strictly fewer calls and tokens overall. An incomplete result cannot qualify. The report never applies a limit or stores a policy. Repeating the experiment incurs the full measurement cost.

The JSON report includes per-task calls and reported tokens, verified task names, retries, unreported usage and elapsed seconds. qualification_tokens includes training and the full control if run. total_reported_tokens also includes the limited batch. paired_tokens_saved compares the two validation runs alone and can be positive even for a regression. It is null without a complete pair. A successful process exit means the experiment ran. Inspect decision for the result.

## Offline results

With a fixed seed and greedy decoding, Qwen3-4B-Instruct-2507 verified three training tasks in eight calls with four retries and 2,684 tokens. It proposed two attempts. Both validation runs verified all four new tasks, each in five calls with one retry and 1,503 tokens. The control took 4.14 seconds and the limited run 4.18 seconds. The decision was no_gain. The entire evaluation used 5,690 tokens and 13.88 seconds.

Qwen3-1.7B verified no training tasks in 16 calls with 12 retries and 5,862 tokens. It stopped before validation after 4.70 seconds. Neither run needed manual corrections. These single runs provide no evidence for reducing the normal budget. The scripted regression additionally verified that losing a fourth-attempt repair causes rejection even with positive token savings.
