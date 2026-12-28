# Phase 22 · Evaluate transfer of a repair lesson

## Acceptance criteria

- Extract a bounded strategy label only after a planned repair fails independent assertions and then passes both suites with complete usage. Retain no source, patch, diagnostic or hidden assertion in the lesson.
- Scope the lesson to the current project, commit, model and task family. Compare fresh tasks with and without the lesson under equal model and sandbox budgets. Never train on the evaluation results.
- Require no lost successes on individual tasks and either more verified repairs or equal successes with fewer tokens and no extra calls. Missing accounting or invalid trials must prevent promotion.
- Keep the experiment separate from normal repairs. Discard the lesson after the trial. Measure successes, calls, retries, elapsed time, tokens and human interventions on two existing offline models.

## Reproduce the paired trial

Use a trusted checkout, Git, Python 3.9+, a supported [sandbox](repair.md) and a trusted [offline chat model](../evals/comparison.md). Run from the repository root with the model alias and port.

~~~bash
cargo build --release --locked
python3 -B -m evals.experience --model candidate --port 18153
~~~

This evaluation generates one disposable project with nine cyclic arithmetic tasks. The seed must pass the public and independent suites after at least one independent rejection. The host inspects the single added return line for a modulo operator or conditional expression. This narrow text heuristic selects one fixed hint from a catalog. No generated wording, variable names, constants or diagnostics are interpolated into the hint. A missing strategy ends the trial without qualification.

Each of eight other tasks runs twice with fresh ledgers. Both synthetic plans use the same root, commit, symbol, source and tests. Only the selected goal in the treatment includes the fixed hint. Each arm has four attempts, 1,024 completion tokens and 45 seconds per task. The operator supplies no external repository or plan. The trial never edits an existing authorization. No hint survives the process. Normal repairs remain unchanged.

The JSON report separates the seed cost from development and transfer pairs. Each pair lists control first. Retries count additional model calls, including repeated proposals. Latency includes the CLI and sandbox. Any lost success fails that group. Otherwise, the group needs more verified repairs or equal nonzero success with lower reported token use and no additional calls. Both groups must qualify. Invalid accounting or a runner failure aborts the experiment. A true result is evidence for further trials only. It does not install a skill.

## Offline results

Paired runs used llama.cpp b13678 on macOS with temperature zero, seed 42, 4,096 context tokens, one slot, reasoning and prompt caching disabled. Both models recovered the seed after three calls and two independent checks. The 1.7B seed cost 805 tokens and 1.29 seconds. The 4B seed cost 847 tokens and 2.03 seconds. No manual corrections were made. Control and treatment values are shown in order.

| Model and label | Group | Passed | Calls | Retries | Tokens | Seconds |
|---|---|---|---|---|---|---|
| Qwen3-1.7B conditional | Development | 1 → 2 of 4 | 13 → 10 | 9 → 6 | 3,762 → 3,274 | 4.07 → 4.54 |
| Qwen3-1.7B conditional | Transfer | 0 → 1 of 4 | 16 → 13 | 12 → 9 | 4,740 → 4,302 | 4.78 → 4.49 |
| Qwen3-4B-Instruct-2507 modulo | Development | 4 → 4 of 4 | 4 → 5 | 0 → 1 | 890 → 1,248 | 3.63 → 4.28 |
| Qwen3-4B-Instruct-2507 modulo | Transfer | 4 → 3 of 4 | 4 → 7 | 0 → 3 | 895 → 2,043 | 3.72 → 4.75 |

The conditional hint qualified on this small sample. The modulo hint lost a previously passing quarter task and was rejected. Development results informed the experiment. Transfer tasks were reserved until the hints were fixed. The two models selected different hints, so these observations cannot distinguish a model effect from a hint effect. Only one family was tested. An independent suite checks every input in the declared cycle and does not establish behavior outside it.
