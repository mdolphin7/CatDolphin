# Phase 59 · Ask about a Python function by phrase

Use a trusted synthetic Git checkout and a trusted offline loopback model. You can now ask a [repository question](phase-17.md) without choosing a file or spelling the function name exactly.

~~~bash
catd --db ./trial.sqlite ask 'How is parcel weight calculated?' --repo ./fixture --infer-focus --model candidate --port 18153
~~~

If the only matching definition is parcel_weight, the JSON answer includes an inferred_focus field with that name. Add [--callers](phase-26.md) for wrapper evidence or combine it with [--require-chain-citations](phase-57.md) to require both citation endpoints. The model sees the same excerpts as a normal search for that literal. Normal search includes nearby lines and substring matches, so active_seats can also retrieve inactive_seats. Keep the report private.

## When to use an explicit focus

The host looks for unindented Python def and async def headers with the opening parenthesis on the same line. It compares the question against lowercase ASCII names with at least two distinct underscore-separated words. Common question words are excluded. Use 2–32 whitespace-separated words. Capitalization and surrounding punctuation are ignored. A question in another language can include an English phrase such as “batch capacity 在哪里计算？”

All name parts must be present. Only one matching header is allowed, and its parts must appear together in order. Two definitions, a nested phrase like queue_size inside pending_queue_size, or competing word orders can all cause abstention. This is a text search. It can miss valid definitions or match examples in strings. It cannot establish which function runs or whether an answer is correct.

Discovery reads at most 32 KiB of header lines, sharing the existing 64 KiB Git output budget and ten-second deadline with evidence retrieval at one commit. Only the selected literal proceeds to ordinary lookup. Discovery neither runs code nor authorizes a repair. On ambiguity or excessive output, omit --infer-focus and supply --focus explicitly. Omit it for backtick phrases, exact snake_case names and change questions too.

## Offline checks

The option selected seven of eight intended names and declined an ambiguous eighth. Both models reproduced the seven explicit-focus answers, citations and reported usage. The larger model cited all seven calculations but incorrectly assumed that adding twelve always gives a positive result. The smaller model cited one calculation.

Four additional projects each had an aliased wrapper, a downstream assertion and 500 unrelated definitions. The host selected all four names with no manual corrections for either model. The table covers these four questions per arm with greedy decoding and seed 42.

| Model | Mode | Return cited | Calls | Tokens | Seconds |
| --- | --- | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | Explicit | 4 | 8 | 1,893 | 3.52 |
| Qwen3-4B-Instruct-2507 | Inferred | 4 | 8 | 1,893 | 3.50 |
| Qwen3-1.7B | Explicit | 0 | 8 | 1,739 | 1.07 |
| Qwen3-1.7B | Inferred | 0 | 8 | 1,739 | 1.14 |

The inferred and explicit reports agreed apart from the added field. The smaller model returned numbers alone. These measurements do not establish a speed or reasoning improvement.

For named JavaScript and TypeScript functions, use [--infer-focus=js](phase-60.md).
