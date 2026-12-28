# Phase 15 · Following evidence across pages

## Acceptance criteria

- Improve on 2/4 three-step lookups and 0/4 two-step lookups on the same local model. Require the exact final value, its supporting line and an unchanged source.
- Preserve the 13/13 short questions, transfer probes and edit proposals. Compare model calls, reported tokens, elapsed time and human corrections.
- Keep the existing read scope, citation checks, action permissions, step, token and time limits. Test direct values, misleading matches, missing definitions and cycles.

## What changed

Ordinary file questions get a suggested read after a first search with no matches. For flat assignments such as `route = Alpine`, a complete excerpt can suggest searching for `Alpine =` when there is exactly one such definition and its line has never been shown. The hint contains only the identifier already seen. Identifiers must start with an ASCII letter, use ASCII letters, digits or underscores and fit the search limit. The model still chooses each action, including whether to answer directly. The original session budgets cover all turns.

Hints do not authorize citations. The model must retrieve the destination to cite it. References are heuristic. Only the first eligible reference on a page is suggested, unrelated assignments may distract the model and literal search may also match longer names. This does not verify the semantics of arbitrary answers. Comparison, verbatim, teaching and proposal modes retain their existing prompts.

## Reproduce locally

Use the [offline model setup](../evals/comparison.md) and a trusted loopback server. From the repository root run the following with its alias and port.

~~~bash
cargo build --release --locked
python3 -B evals/local.py --model candidate --port 18153 --chains
python3 -B evals/local.py --model candidate --port 18153 --profiles --stream
python3 -B evals/local.py --model candidate --port 18153 --routes
~~~

## Results

Single passes on macOS with Qwen3-4B-Instruct-2507, llama.cpp b13678, temperature 0, seed 42, context 4096, one slot, reasoning and prompt caching disabled. The first three lookup suites informed development. The separate queue questions were run after freezing the prompts.

| Synthetic cases | 2202c45 | Candidate | Tokens before | Tokens after |
|---|---:|---:|---:|---:|
| Profiles, SSE | 0/4 | 4/4 | 1,540 | 4,860 |
| Three-step chains | 2/4 | 4/4 | 12,693 | 5,969 |
| Direct and indirect routes | 5/6 | 6/6 | 4,613 | 3,364 |
| Existing questions, probes and edits | 13/13 | 13/13 | 4,252 | 4,252 |
| Separate queue questions | 0/4 | 4/4 | 1,535 | 2,707 |
| Total | 20/31 | 31/31 | 24,633 | 21,152 |

The queue cases used 24 lines with default_queue on line 4 and the referenced state on line 13, 16, 19 or 22. The four pairs were Silver/quiet, delta/fast, kilo/delayed and ocean/busy. Each required the state and its assignment line.

Calls rose from 78 to 85 as some early failures became completed lookups. Summed task times were 26.37 and 24.88 seconds. Usage was reported on every call. There were no manual corrections during either run. These small, related fixtures measure a narrow lookup behavior. Timing and accuracy may vary across models and machines.
