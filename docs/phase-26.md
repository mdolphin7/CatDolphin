# Phase 26 · Trace Python callers across a committed project

## Acceptance criteria

- Start with one Python symbol and find downstream callers and tests without selecting files. Keep ambiguous links visible and ignore imports from unrelated modules during expansion.
- Bound traversal and shared Git output. Pin one commit, stop cycles, deduplicate evidence and keep model citations separate from retrieved rows. Preserve default lookup and repair authorization.
- Compare ordinary and expanded lookup with the same offline model and budgets on separate synthetic projects. Check every retrieved location against the commit.

## Try it

Use a trusted synthetic checkout as described in [repository lookup](phase-17.md). The first command needs no model or ledger. The second can send additional tracked context to the selected local model.

~~~bash
catd locate rental_days --repo ./fixture --callers
catd --db ./trial.sqlite ask 'Every started day is billed. What downstream assertion exposes the bug in rental_days? Cite both calculation and assertion.' --repo ./fixture --callers --model candidate --port 18153
~~~

The optional caller_trace contains edges from a callee definition to an importing wrapper and tests for reached wrappers. Each edge identifies the import and call lines. The wrapper definition is immediately above the call. Direct test candidates for the original symbol remain separate. The matched flag still refers to the original literal. Use the path and line on cited rows to check generated claims. A number in model prose can refer to the temporary evidence list.

This text heuristic recognizes absolute single-name imports, a top-level one-line def and an immediately following indented return starting with a direct call. It also recognizes [simple aliases in nearby wrappers](phase-55.md). Methods, intermediate statements, multiline calls and dynamic dispatch can be missed. Strings, rebinding and duplicate definitions can produce misleading links. The trace cannot authorize execution. It runs no repository code and never selects repair inputs.

Up to seven additional file and symbol pairs are searched breadth first. The trace marks truncated when more pairs, more than 32 edges or more than 32 downstream test links are found. All searches share ten seconds and 64 KiB of Git output. Exceeding either budget fails the lookup. A false truncation flag does not establish complete coverage.

## Offline check

Qwen3-4B-Instruct-2507 had six calls, 1,024 completion tokens and 45 seconds per question. Each project contained two wrappers, a same-name distraction, 100 unrelated modules and a dirty working file. No manual corrections were made.

| Project | Ordinary lookup | With callers |
| --- | --- | --- |
| Freight | 2 calls, 527 tokens, 1.35 s | 3 calls, 1,187 tokens, 2.51 s |
| Rental, held out | 2 calls, 649 tokens, 2.13 s | 3 calls, 1,349 tokens, 2.99 s |

Only expanded lookup retrieved and cited the downstream assertion in both projects. On rental it also cited the faulty division and identified the computed 10 versus expected 17. On freight it omitted the calculation citation and questioned the test expectation. The two trials show a retrieval gain at higher cost. They do not establish reliable diagnosis.
