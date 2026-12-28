# Phase 29 · Locate a return inside the reviewed function

## Acceptance criteria

- Reuse the sandbox's baseline syntax tree. Use only a unique standalone single-line return in the approved function for the example line. Exclude nested scopes, lookalike strings and unrelated functions.
- Keep the existing fallback for ambiguous targets. Preserve unplanned behavior, independent suite privacy, model budgets and all edit checks. Never change the submitted line number.
- Compare equivalent runs on multi-function tasks, prior single-function tasks and fresh held-out cases. Check exact outcomes, usage, retries, manual corrections and elapsed time on both offline models.

## Behavior

The [reviewed repair plan](phase-28.md) already names the only editable function. The sandbox now uses its existing parse of the original source to find a single return belonging to that function, including inside a conditional. Functions and classes nested within it are skipped. The hint requires a UTF-8 source encoding. A return spanning multiple lines or sharing a line with other code gets no hint. The host checks the visible baseline's line against the pinned source before putting its number in the JSON example. With no unique supported return, the example stays at line 2. Unplanned repairs retain their file-wide heuristic.

The example has no authority. A model choosing an unrelated function still fails the original edit checks. No extra Git reads, model calls or sandbox launches are needed for discovery. Independent checks do not supply prompt data.

## Offline comparison

Each batch used four tasks, four attempts per task, 1,024 completion tokens and 45 seconds per task with no manual corrections. Both versions used one shared policy and two private downstream wrappers per task. The development batch added an unrelated function before the target. The separate batch used late fees, net weight, decimal digits and packing with helpers, a misleading docstring and a conditional guard.

| Batch | Model | Verified before → after | Retries | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- |
| Development | Qwen3-4B-Instruct-2507 | 0 → 4 | 12 → 3 | 5,281 → 2,023 | 7.13 → 5.20 |
| Development | Qwen3-1.7B | 0 → 1 | 12 → 9 | 5,515 → 4,406 | 4.74 → 4.54 |
| Separate | Qwen3-4B-Instruct-2507 | 4 → 4 | 1 → 1 | 1,491 → 1,491 | 4.23 → 4.24 |
| Separate | Qwen3-1.7B | 1 → 2 | 9 → 6 | 4,505 → 3,356 | 3.83 → 3.49 |

All earlier successes in the comparison were retained. The larger model saw no gain on the separate batch. These single runs cover short synthetic functions only.
