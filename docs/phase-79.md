# Recover conditional expressions in reviewed batches

When a model retries a [reviewed batch task](phase-24.md) with a bare
conditional expression, the host can supply the missing return keyword.
This uses the [same bounded recovery](phase-76.md) as verified pairs and
requires an independent suite. No additional option or model call is needed.
The first attempt and single-task commands still require a return statement.

Every candidate must pass the existing line, syntax tree, sandbox and test
checks. A recovered edit counts as an attempt, and an identical failed patch
still counts as a repeat. Ordinary batches deliver separate receipts. Only
explicit pair verification can produce a combined patch.

## Paired offline results

Each comparison used the same synthetic commit and reviewed plan, separate
ledgers, four attempts, 1,024 output tokens and 45 seconds per task. Both
models ran at temperature zero and seed 42 without manual corrections.

| Model | Verified tasks | Calls | Reported tokens | Seconds |
| --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 17 → 29 of 36 | 100 → 76 | 31,431 → 22,350 | 62.58 → 55.43 |
| Qwen3 1.7B | 15 → 15 of 36 | 109 → 109 | 34,965 → 34,965 | 39.21 → 38.88 |

Eight related subtraction tasks motivated this change. The 4B model recovered
all eight. On 24 other regression cases it improved from 14 to 17 passes.
On four fresh cases with the execution order reversed it improved from three
to four. Both models retained every earlier success with byte-identical patch
text. The measurements count individual repairs and include failed work.
They do not establish success on arbitrary projects or combined workflows.
