# Find JavaScript and TypeScript functions by phrase

Use a trusted synthetic checkout and a trusted offline loopback model. Ask about a function without picking a file or typing its exact capitalization.

~~~bash
catd --db ./trial.sqlite ask 'What does invoice total subtract?' --repo ./fixture --infer-focus=js --model candidate --port 18153
~~~

Check the **inferred_focus** field in the JSON answer. With a unique invoiceTotal declaration, the model receives the same evidence as an explicit search for that literal. Normal lookup can include nearby lines, substring matches and other source languages. Discovery headers are never added to the prompt. Keep reports private.

## What qualifies

Use adjacent English words in order, including in a mixed-language question. The [Python phrase rules](phase-59.md) for question length and common words still apply. JavaScript mode splits lowerCamelCase at each uppercase letter. Prefer --focus for acronyms, methods, arrows, multiline headers or ambiguous names.

The host looks for named function declarations in .js, .ts and .tsx. It recognizes indentation, exports, async functions and generic TypeScript headers. A matching variable, class, generator, Python definition or second declaration can block selection. These checks only recognize simple line prefixes. Strings and comments can look like declarations. The search cannot resolve imports, scopes or runtime behavior.

The option requires --repo and excludes --focus, --changes-since and --callers. Bare --infer-focus still selects Python. The host searches fixed declaration prefixes at the pinned commit. Discovery has a 32 KiB output limit within the shared 64 KiB and ten-second search limits. No repository code runs or gains permission to run.

## Offline checks

Two offline models reproduced the explicit-focus answers, usage and citation flags on four synthetic projects with 600 unrelated declarations each. A separate set included generics, indentation, TSX and async exports with 650 unrelated declarations per project. Each model answered four questions in each mode on this second set with greedy decoding, seed 42 and no manual corrections.

| Model | Mode | Return line cited | Calls | Tokens | Seconds |
| --- | --- | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | Explicit | 4/4 | 8 | 1,471 | 2.54 |
| Qwen3-4B-Instruct-2507 | Inferred | 4/4 | 8 | 1,471 | 2.59 |
| Qwen3-1.7B | Explicit | 1/4 | 8 | 1,404 | 0.94 |
| Qwen3-1.7B | Inferred | 1/4 | 8 | 1,404 | 0.97 |

Both modes returned identical answers. The smaller model returned numbers alone and missed three calculations. Selecting the expected function cannot establish answer quality.
