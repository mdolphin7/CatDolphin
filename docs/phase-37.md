# Phase 37 · Inspect changes between committed snapshots

## Acceptance criteria

- Require a trusted synthetic Git root and full base commit ID. Pin HEAD once. Ignore dirty files, aliases, hidden and unsupported paths, symlinks and binary content. Do not run external diffs, text conversion or project code.
- Return only bounded, independently checkable old and new source locations in JSON. Keep removed and added lines distinct, with context and explicit omission behavior. Never silently truncate a successful result.
- Test multi-file changes, additions, deletions, renames, misleading source text, limits and invalid revisions. Compare against HEAD-only retrieval on independent synthetic projects. Do not contact a model, open a ledger or write a patch.

## Inspect a pair of commits

Use [the release CLI](../README.md#set-up-the-cli) and a disposable, trusted synthetic Git project with at least two commits. Review what may appear in terminal output before running the command.

~~~bash
base=$(git -C ./fixture rev-parse --verify 'HEAD~1^{commit}')
catd changes --repo ./fixture --base "$base"
~~~

Supply the full lowercase commit ID. Branches, abbreviated IDs, tags and blob IDs are rejected. HEAD is pinned at the start of the command. The two commits need not be adjacent. Each file has a path, a kind (A, D or M) and two lists. Look up before rows in base and after rows in head. Each row has a one-based line number, a changed flag and exact text including its original line ending when present. A changed row is a removal on the old side or an addition on the new side. One adjacent line on either side supplies context. Repeated lines can have multiple valid alignments. Renames appear as separate deletions and additions.

The host reads raw Git object IDs and compares text in memory. It does not execute project code, apply patches, contact a model or open a ledger. The preview is limited to the [repository search extensions](phase-17.md). Hidden paths and unsupported extensions are outside the search. The omitted count covers filtered records within that search, including non-regular files, mode-only changes, non-UTF-8 data and binary controls. Only ASCII path components with letters, digits, spaces, dots, underscores and hyphens are supported. Common test and private names are excluded by convention. This heuristic cannot identify all private content. Use only projects whose source is safe to display.

The ten-second lookup allows 16 eligible file pairs, paths of up to 240 bytes, 512 lines per blob and 480 bytes per displayed line. Git metadata after resolving HEAD and the old and new blobs share a 64 KiB budget. The encoded receipt also has a 64 KiB limit. Exceeding a content budget fails the whole preview. No omitted content should be inferred from an empty result.

## Offline checks

Two synthetic projects each had 100 unrelated modules, two changed files and dirty working data. Every returned line matched its pinned blob. A seconds-to-milliseconds change retained a multiplication by 1,000, changing the computed expiry from 15,000 to 15,000,000 ms. A separate discount example changed 20 percent to a fraction of 0.2 but retained division by 100. The payable amount on 100 changed from 80 to 99.8.

The preview itself used zero model calls. In a separate experiment, the operator supplied synthetic excerpts through the existing file question command. Both models cited all four old and new rows in both paired trials. Each question used two calls with no manual corrections. Qwen3-4B-Instruct-2507 used 907 reported tokens with current lines only and 1,281 with paired lines. Qwen3-1.7B used 854 and 978 respectively. The larger model gave conflicting conclusions on expiry and calculated the new price as 98. Neither model reliably diagnosed both cases. The receipt establishes source locations only.
