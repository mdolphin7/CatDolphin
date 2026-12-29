# Recover conditional expressions on verified pair retries

Some local models respond to a rejected function call with the right conditional
expression but omit the return keyword. On retries under `--verify-pair`, the
host now supplies that keyword for a bounded, single-line ASCII candidate with
an `if` followed by an `else`. It keeps the requested line and expression.
The first attempt and single-task repairs retain their existing format checks.
[Reviewed batches](phase-79.md) now also support this recovery.

This only constructs a candidate. The original return line, length, duplicate,
sandbox AST, visible suite, independent suite, combined replay and final HEAD
checks still apply. A retry still consumes its attempt and reported usage.
No additional request, model-specific rule or prompt example is introduced.

## Offline comparison

Each of ten disposable projects contained two repairs, shared settings, private
downstream checks, a separate integration suite and 100 unrelated modules.
Each arm used the same reviewed commit and goals with preflight enabled,
four attempts, 1,024 output tokens and 45 seconds per task. Both local models
used temperature zero and seed 42. No manual corrections were made.

| Model | Individual passes | Verified pairs | Calls | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 13 → 17 | 4 → 7 | 47 → 39 | 14,874 → 11,809 | 33.02 → 33.70 |
| Qwen3 1.7B | 6 → 6 | 1 → 1 | 65 → 65 | 21,515 → 21,515 | 23.71 → 24.10 |

The first four workflows informed diagnosis. The next four added one verified
pair on 4B and the final two new cases added another. No previously verified
repair was lost. Including failed work, 4B used about 3,719 → 1,687 tokens
per verified pair. Total elapsed time increased slightly. These small synthetic
samples do not establish general success rates. Only one model benefited.
