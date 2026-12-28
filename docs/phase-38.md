# Phase 38 · Ask about reviewed source changes

## Acceptance criteria

- Keep local preview model-free. Require a separate explicit question, trusted repository and two full commit IDs for model use. Rebuild the bounded evidence from Git. Fail before inference on stale selection and withhold the answer if HEAD moves before publication.
- Bind every accepted citation to a complete observed line with its side, revision, path, source line and changed flag. Reject ambiguous mappings, oversized context, unrelated options and unseen references. Distinguish missing coverage from semantic correctness.
- Preserve loopback transport, original budgets, cancellation, usage and no-writeback constraints. Compare current-only and paired evidence on new synthetic interface changes, including a compatible control, with both offline models.

## Review before sharing

Use a trusted synthetic Git checkout and a trusted offline loopback server. Keep the ledger and shell output outside the checkout. First run the [local preview](phase-37.md) with the full base commit ID. Inspect all displayed paths and text, including removed lines and context. The preview's naming filters cannot identify every private file. Only proceed if the entire eligible diff may be shared with the server.

~~~bash
catd changes --repo ./fixture --base FULL_BASE_ID
catd --db ./review.sqlite ask 'Does the emitted event match what the consumer accepts before and after? Cite both files.' \
  --repo ./fixture --changes-since FULL_BASE_ID --expect-head FULL_REVIEWED_HEAD_ID \
  --model candidate --port 18153 --max-steps 6 --max-output-tokens 1024 --timeout-secs 45
~~~

Replace both IDs with the exact lowercase values from the preview. The host rebuilds the comparison from Git. It checks HEAD before each model request and immediately before publication. A mismatch withholds the answer and preserves usage already reported. These checks do not lock the repository. The evidence stays pinned even if HEAD moves between checks.

Each evidence item contains the temporary index used for the question, side, revision, path, one-based source line, changed flag and original text. Only complete observations can be cited. At least one changed line must be cited on each side with changes. A pure addition requires only an after citation and a pure deletion only a before citation. Context can supplement those lines. Citations need not cover every changed file. Check the structured locations and the preview's omissions before relying on the generated text. Prose can confuse temporary indexes with source lines or contradict itself.

The existing preview limits apply. Quoted evidence is also limited to 512 characters per row and 64 KiB overall. Empty or oversized input fails before inference. This mode does not accept --focus, --callers, file inputs, memory, or proposals. It never executes project code or applies edits.

## Offline comparison

Three fresh two-file projects changed event names, routes and request headers. Each contained 100 unrelated modules and dirty working data. The route change retained compatibility. In the other cases the updated consumer did not accept the new producer value. The same question used six calls at most, 1,024 completion tokens and 45 seconds. No manual corrections were made.

| Model | Mode | Answers published | Both files at both revisions cited | Calls | Reported tokens | Seconds |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | HEAD only | 3/3 | 0/3 | 6 | 1,483 | 4.18 |
| Qwen3-4B-Instruct-2507 | Paired | 3/3 | 3/3 | 6 | 2,044 | 6.48 |
| Qwen3-1.7B | HEAD only | 3/3 | 0/3 | 6 | 1,300 | 1.39 |
| Qwen3-1.7B | Paired | 0/3 | 0/3 | 6 | 1,813 | 2.46 |

The HEAD-only runs could not establish prior behavior. With both commits the larger model described all three transitions correctly in its detailed explanations, though the opening event verdict was ambiguous. The smaller model failed the two-sided citation requirement on all three tasks. These single runs do not establish general review accuracy. In particular, citations cannot validate arithmetic.
