# Phase 50 · Identify unchanged return lines

A [reviewed batch](phase-25.md) now records `unchanged` when a proposed return line matches the original text after restoring its indentation. The [Run explorer](phase-49.md) labels this first outcome **Unchanged return line**. Older reports keep their original `invalid_edit` labels because they lack evidence for reclassification.

The host first checks the reply format, line bounds, return prefix, control characters and 512-byte replacement limit including indentation. An unchanged line produces no diff and goes through no candidate test. This comparison only describes text at the submitted line. It cannot establish function ownership, syntax or semantic equivalence. A distinct proposal still needs the original sandbox and function checks.

An unchanged reply spends its attempt and token budget. Missing usage still takes precedence. Only an actual previously failed patch can count as `repeated` or qualify for [duplicate context compaction](phase-48.md). Prompts, feedback, permissions and the ledger schema are unchanged. The retry and compaction evaluators report separate attempt counts for `invalid_edit`, `unchanged` and `repeated`.

## Offline checks

Two offline models each ran eight synthetic tasks with shared policies and independent downstream checks. Four tasks covered billing, capacity and wraparound. Four others used different units, offsets and limits. Each allowed four attempts, 1,024 completion tokens and 45 seconds. No manual corrections were made.

| Model | Verified | Calls | Retries | Unchanged | Repeated | Tokens | Seconds before → after |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 7/8 | 14 | 6 | 0 | 3 | 4,009 | 9.91 → 9.89 |
| Qwen3-1.7B | 1/8 | 29 | 21 | 24 | 3 | 9,296 | 7.44 → 7.43 |

All 24 formerly invalid attempts on the smaller model copied the original line. Replacing the new label with the legacy label reproduced both earlier reports except for fixture commit IDs and elapsed times. Successful patches and usage matched exactly. More specific retry wording had shown no benefit in a separate trial and remains disabled. These observations do not justify stopping a task after an unchanged reply.
