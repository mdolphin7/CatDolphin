# Preview repository evidence before a model call

Use a trusted synthetic checkout. The first command shows the commit, inferred function name, candidate links and source excerpts. It opens no ledger and makes no model calls. Keep the output private.

~~~bash
catd locate 'How is parcel weight calculated?' --repo ./fixture --infer-focus --whole-identifier
~~~

Review the retrieved rows. To ask about that snapshot, replace FULL_COMMIT_ID with the complete base value you reviewed. Use a trusted offline loopback model and keep the question, repository and retrieval options the same.

~~~bash
catd --db ./trial.sqlite ask 'How is parcel weight calculated?' --repo ./fixture --infer-focus --whole-identifier --lookup-head FULL_COMMIT_ID --model candidate --port 18153
~~~

## Choose the same search

- For literal lookup, give locate the literal itself and use that value with --focus in ask. Without an inference flag, locate treats its argument literally even when it looks like a question.
- Use [--infer-focus](phase-59.md) for Python or [--infer-focus=js](phase-60.md) for JavaScript and TypeScript. A [whole identifier](phase-61.md) search can narrow either mode.
- For [Python callers](phase-26.md), use --callers in both commands and omit --whole-identifier. The optional [citation requirement](phase-57.md) applies only to answers. A preview has no model citations.

## What the commit check covers

Both commands accept --lookup-head. An initial mismatch stops before discovery. A pinned question checks HEAD again before each model request and before publishing the answer. If a check detects a change, there is no answer on stdout. Earlier requests may already have sent data to the local model and remain in the ledger. A pinned preview also checks before publication.

These are point-in-time checks. They do not lock Git or detect a change that was reverted between checks. All evidence comes from the initial commit. The ID alone does not bind the question, flags or repository path. No report grants permission to run code. For [change questions](phase-38.md), continue using --changes-since and --expect-head together.

## Offline checks

Eight disposable projects included four new cases, longer names and dirty working trees. For each model the preview rows matched the answer rows before citation marks. Pinned and unpinned questions returned identical answers, citations and usage. Each arm allowed six steps, 1,024 completion tokens and 45 seconds per question. No manual corrections were made.

| Model | Calls per arm | Tokens per arm | Unpinned seconds | Pinned seconds | Calculation cited |
| --- | ---: | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | 16 | 2,769 | 4.17 | 4.48 | 8/8 |
| Qwen3-1.7B | 16 | 2,806 | 2.17 | 2.72 | 7/8 |

Times exclude the separate previews. The smaller model sometimes returned only a number. Matching the preview establishes what evidence was available, without establishing that the answer was correct.

[Compare two explicit identifiers](phase-63.md) with a single lookup and separate citations.
