# Phase 55 · Follow a Python import alias

Use [caller lookup](phase-26.md) on a trusted synthetic project. The following example searches the committed tree for callers of box_count, including wrappers that import it under a different name.

~~~bash
catd locate box_count --repo ./fixture --callers
~~~

A wrapper can now look like this.

~~~python
from packing import box_count as crates

def price(x):
    return crates(x) * 3
~~~

The edge names box_count as the callee, crates as its local alias and price as the caller. Follow-up searches use the wrapper name. The alias never becomes a search term or path. Edges for direct imports omit the alias field. Run the same lookup with an [offline question](phase-26.md) to let the model inspect the expanded evidence.

## Scope

Alias support applies only to read-only caller tracing. It recognizes one absolute import with an ASCII identifier, a nearby top-level function and a direct call at the start of its return expression. The return must be immediately below the definition and within three lines of the import. A blank line between import and definition is allowed. An intervening statement, a semicolon in the return or another visible occurrence of the alias, including a parameter, prevents a link.

These are lexical hints from bounded excerpts. Unseen rebinding, strings, comments and dynamic dispatch can still mislead the trace. A missed link does not prove there are no callers. Direct test selection, repair authorization, ordinary lookup and the original time, byte and traversal limits remain unchanged. No project code runs during lookup.

## Offline checks

Two synthetic projects had two aliased wrappers each, a visible downstream assertion, a same-name distraction, 100 unrelated files and a dirty checkout. Before the change, caller lookup found neither chain. Afterward it found both edges and the assertion in each project. Each row was checked against the pinned commit. Each question allowed six calls, 1,024 output tokens and 45 seconds without manual corrections.

| Model | Project | Cited assertion before → after | Calls | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Rental | No → Yes | 2 → 3 | 688 → 1,303 | 2.41 → 2.74 |
| Qwen3-4B-Instruct-2507 | Parcel | No → Yes | 2 → 3 | 398 → 1,079 | 0.50 → 2.13 |
| Qwen3-1.7B | Rental | No → Yes | 2 → 2 | 444 → 407 | 0.30 → 0.29 |
| Qwen3-1.7B | Parcel | No → No | 2 → 2 | 406 → 542 | 0.26 → 0.52 |

On two additional projects with a shadowed parameter and different import layouts, all four answers with caller tracing cited the downstream assertion. Ordinary lookup retrieved none of those assertions. None of the four expanded answers cited the original calculation as requested. The smaller model returned only the expected number. Finding and citing the assertion cannot establish a correct explanation.

Open [Caller explorer](phase-56.md) to inspect an exported trace and its reported citations offline.
