# Phase 30 · Target a return observed in visible tests

## Acceptance criteria

- For a reviewed Python function with multiple eligible returns, use only one unambiguous return line observed during the visible baseline. Never profile independent checks or candidate runs.
- Keep the observation bounded, scoped to the exact source and approved definition, and independent of any returned data. Preserve fallback on ambiguity or incomplete observation. Keep all authorization, budget, isolation and edit checks unchanged.
- Compare under equal budgets on guard clauses and separate held-out tasks with both early and late returns. Check for regressions on single-return tasks and measure overhead before adoption.

## Behavior

The [reviewed task](phase-29.md) still supplies the only editable function. For a function with several standalone return statements, the sandbox observes the visible test run using a temporary Python profile hook. It matches the source file, function name and definition line against the pinned source. The runner keeps at most one observed line number. The host uses it only as a JSON example. The model still chooses the edit and the original checks still decide whether to accept it.

The hook stops by 8,192 events. Multiple observed return lines, a missing or ambiguous return event, a null result, or an exhausted event budget leave the example at line 2. Decorated functions with multiple returns and generators receive no branch hint. No hook is installed for independent verification or patch replay. The hook observes the current thread only and is visible to tests that inspect profiling state. Use trusted, deterministic single-threaded fixtures. A line reached by tests is not necessarily the cause of failure.

## Offline comparison

Four guard-clause tasks and four separate tasks (delivery charges, active minutes, debt and packing) ran with four attempts, 1,024 completion tokens and 45 seconds per task. Two separate cases required an early return and two required a later return. Each had a shared module and two independent wrappers. No manual corrections were made.

| Batch | Model | Verified before → after | Retries | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- |
| Guard | Qwen3-4B-Instruct-2507 | 1 → 4 | 10 → 4 | 4,779 → 2,494 | 7.21 → 5.69 |
| Guard | Qwen3-1.7B | 0 → 0 | 12 → 12 | 5,536 → 5,604 | 4.02 → 4.13 |
| Separate | Qwen3-4B-Instruct-2507 | 4 → 4 | 2 → 2 | 1,896 → 1,896 | 4.59 → 4.66 |
| Separate | Qwen3-1.7B | 0 → 1 | 12 → 11 | 5,752 → 5,293 | 4.17 → 4.41 |

No previously passing case failed. Eight prior single-return cases retained 8/8 on 4B and 3/8 on 1.7B. The smaller model used more tokens on the guard tasks without improving success. These are single runs, and wall times include both inference and verification.
