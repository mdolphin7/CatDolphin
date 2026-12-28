# Phase 19 · Reproducible project repairs

## Acceptance criteria

- Run an offline project repair from a clean release build and a trusted loopback model. Select a task by name without selecting files. Support multiple failure types, single and batch runs.
- Use disposable synthetic Git repositories with 100 unrelated files and four same-name decoys. Require a unique complete candidate matching the fixture's trusted paths and original commit. Reject ambiguous, stale, truncated or mismatched lookups before repair.
- Keep independent test contents out of model messages. Verify the returned commit, paths, test counts and usage against an isolated ledger. Never execute generated code outside the sandbox or write back a patch.
- Show the reviewable patch on success. Preserve per-task failures, time, retries and reported usage. Measure at least two offline models with identical budgets. Keep ordinary repositories read-only during lookup.

## Run a project trial

Use a trusted checkout on macOS or Linux with Git, Python 3.9+, the [repair sandbox](repair.md) and a trusted [offline model server](../evals/comparison.md). From the repository root, substitute your local alias and port.

~~~bash
cargo build --release --locked
python3 -I evals/project.py --model candidate --port 18153 --task next_hour
python3 -I evals/project.py --model candidate --port 18153 --task all
~~~

Choose step_count, next_hour, cutoff_reached or all. Choosing a task authorizes only that internally generated fixture. There is no repository, path, source or command argument. Every trial creates a separate 108-file Git repository, runs locate, checks the candidate against the known source and test, and passes the fixture commit to repair --expect-head. The public test covers one example. A separate sandbox checks additional inputs using --holdout. The trial shows a patch only when both suites pass and all model calls have reported usage. The standalone repair CLI still permits missing usage. The temporary project and ledger are removed on normal exit.

Each JSON line reports one task. Inspect passed, the candidate, reported usage, elapsed seconds, holdout inputs and the patch. Setup failures may have no usage. The process exits unsuccessfully if any task fails, after attempting the remaining tasks. A host deadline can interrupt accounting. Each repair has at most four attempts, 1,024 completion tokens and 45 seconds. Only one Python return expression can change. The synthetic project is intentionally trusted. Do not substitute paths inferred from an arbitrary checkout for the approved inputs.

## Offline measurements

Single runs with llama.cpp b13678, temperature zero, seed 42, 4,096 context tokens, one slot, reasoning and prompt cache disabled. Both models located the intended paths in all three projects. No manual corrections were made and all calls reported usage.

| Model | Verified | Calls | Retries | Input + output tokens | Total seconds |
|---|---:|---:|---:|---:|---:|
| Qwen3-4B-Instruct-2507 | 3/3 | 5 | 2 | 1,280 | 4.526 |
| Qwen3-1.7B | 1/3 | 9 | 6 | 2,640 | 4.619 |

The larger model passed 17 grouping inputs, 24 rollover inputs and 12 threshold inputs. The smaller model passed only the threshold task. It exhausted four attempts on each of the other two and published neither patch. These tasks reuse earlier experiments. They measure the integrated workflow on three known faults.
