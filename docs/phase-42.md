# Phase 42 · Spot overlapping batch proposals

A [reviewed batch](phase-24.md) checks each proposed repair against the same original commit. Two tasks can pass all their tests and still change the same line. Inspect the top-level `patch_overlaps` array in the CLI report, including on partial failure.

~~~json
{
  "patch_overlaps": [
    {"tasks": ["minutes", "copies"], "kind": "changed_context"},
    {"tasks": ["retail", "trade"], "kind": "same_line"}
  ]
}
~~~

- `same_line` means both proposals replace the same original line. Check for duplicate suggestions or incompatible goals.
- `changed_context` means one replacement changes a line required as context by the other patch. Even separate functions can trigger this warning. Review the edits together before preparing a combined diff.

Only verified proposals are compared. Pairs follow selection order. Paths are compared ignoring ASCII case to flag potential aliases. This can overreport on case-sensitive systems. The host uses the verified replacement positions and the same three-line radius used to produce each diff. Merely sharing unchanged context does not trigger a warning. Eight tasks yield at most 28 pairs.

An empty array cannot establish that patches apply together or that the resulting program works. Older reports without the field have no overlap assessment. Overlap detection alone never combines patches. For two functions in one module, see [pair verification](phase-43.md). Warnings leave individual results, exit status and usage unchanged. The watcher and experience history receive no new data.

## Offline comparison

Two synthetic projects each contained 100 unrelated modules and four reviewed tasks. The first had two nearby functions and two incompatible requests for a single function. The second moved the separate functions farther apart and changed the tasks. Each task had four attempts, 1,024 completion tokens and 45 seconds. Each batch verified 4/4 with four calls, zero retries and no manual corrections.

| Model | Project | Tokens in each run | Seconds before → after |
| --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | First | 889 | 3.18 → 3.32 |
| Qwen3-1.7B | First | 903 | 2.73 → 2.77 |
| Qwen3-4B-Instruct-2507 | Second | 951 | 3.26 → 3.28 |
| Qwen3-1.7B | Second | 969 | 2.74 → 2.82 |

All 16 patch texts and usage totals matched the original runs. In isolated synthetic directories, Git checked each same-file pair in both orders without applying it. All six pairs that failed the check had warnings. The two pairs that passed had none. This small sample does not measure general conflict detection or runtime compatibility.
