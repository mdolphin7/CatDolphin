# Phase 16 · Offline repair

## Acceptance criteria

- Reproduce the six synthetic return-expression failures with the original two-attempt budget. Improve the 1/6 baseline and measure a separate set of unseen tasks after freezing the change.
- Measure exact sandbox passes, calls, retries, recoveries, elapsed time, human corrections and reported tokens. Compare with the same binary settings and offline model. No per-case prompts.
- Keep the original HEAD, sandbox, AST checks, test suite identity and publication checks. Never apply generated patches to the checkout or execute them outside the test sandbox.
- Demonstrate an isolated repair from the local workbench with its patch and verification result in a subsequent increment.

## Reproduce the benchmark

Build the release CLI and follow the [offline model setup](../evals/comparison.md). Run on a supported [repair sandbox](repair.md). Use the same model, port and generation settings for each binary.

~~~bash
cargo build --release --locked
python3 -B evals/compare.py --repair-suite development --model candidate --port 18153
python3 -B evals/compare.py --repair-suite transfer --model candidate --port 18153
~~~

Each task creates a temporary Git repository with a broken function and a trusted test. The host gives the model the same goal on every task. The verifier identifies the first failing assertion's location when available. The controller quotes up to 256 characters from the pinned test line, including on retries. An unsupported function call gets a specific rejection before import. Existing limits and the sandbox still apply. A passing row requires a verified patch, a reproduced failure, matching call accounting and unchanged source and test bytes. Inspect the report for failed rows. The command can complete successfully even when some repairs fail.

## Offline results

Single paired runs on macOS with Qwen3-4B-Instruct-2507, llama.cpp b13678, temperature 0, seed 42, context 4096, one slot, reasoning and prompt caching disabled. Both runs allowed two attempts per task. The transfer suite used six other functions and was run after freezing the prompt. The model saw each task's tests. Neither suite measures performance on hidden assertions.

| Suite | Version | Passed | Calls | Retried | Recovered | Reported tokens | Total seconds |
|---|---|---:|---:|---:|---:|---:|---:|
| Development | 5b15a3d | 1/6 | 11 | 5 | 0 | 2,421 | 5.451 |
| Development | Updated | 5/6 | 9 | 3 | 2 | 2,474 | 5.626 |
| Transfer | 5b15a3d | 1/6 | 11 | 5 | 0 | 2,316 | 4.236 |
| Transfer | Updated | 5/6 | 9 | 3 | 2 | 2,339 | 4.616 |

All calls reported usage. Neither run needed manual corrections. Total tokens and elapsed time rose slightly. The updated model exhausted the budget for cap_100 and scale. These small, single-expression fixtures cannot establish repository-level coding ability.

## Try the sandbox repair in a browser

Start the [question workbench](phase-15c.md) with a trusted offline model on a Mac or Linux machine with Git and a supported [test sandbox](repair.md). Select **试修分页错误** without choosing any files. The demo calculates how many pages are needed for ten items per page. The original expression drops a partial page, so eleven items produce one page instead of two.

The browser sends an empty JSON object. The workbench creates its own temporary Git repository with a fixed Python module and a single test covering five inputs. Only this fixture goes to the repair command. The demo ignores the question and selected files, accepts no code or paths from the browser and shares the workbench concurrency and request limits. It permits two model attempts within 45 seconds and 1,024 completion tokens. A successful result shows the patch, test counts, elapsed time and reported usage. A failure publishes no patch. The demo removes the temporary repository on normal completion and never writes the change back to a user project.

In one local browser trial, the initial test failed and the second attempt passed the same test in the sandbox. The page showed 1.4 seconds, 550 input tokens and 54 output tokens. Switching to the cross-file question example cleared the patch and displayed the correct citation with separate usage. No manual correction was needed. This fixed demonstration covers one return expression. It does not establish general repair capability or correctness on untested inputs.
