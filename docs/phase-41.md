# Phase 41 · Compare literals independently

Open [Change review](../ui/review.html) with a [synthetic preview](phase-40.md) and choose **Compare changed literals**. The optional answer has no role in this calculation. Select the numbered buttons to inspect the exact source rows. Loading another review or clearing the tab removes the comparison.

For each revision, two strings are checked for equality. A string paired with a list is checked for exact, case-sensitive membership. For example, changing a requested value from `HTTP` to `HTTP2` while changing the list from `["HTTP"]` to `["HTTP22"]` changes the result from Yes to No.

The preview must report zero omissions and exactly two modified files with one changed assignment per side in each file. Each assignment must keep its name and shape across revisions. Use a simple ASCII identifier, an equals sign and a double-quoted nonempty string or a flat list of these strings. String contents are limited to ASCII letters, digits, underscores, dots, slashes and hyphens. Two lists, expressions, comments on the same line and other unsupported forms yield no result.

The comparison checks only exported text. It cannot establish that the assignments execute, interact or determine runtime behavior. It neither scores nor corrects model answers. No code runs from the preview. The viewer reads no additional files and makes no model calls.

## Independent checks

Four new synthetic changes covered all four membership transitions, shifted line numbers, reversed file order, case differences and partial matches. Each repository contained 100 unrelated files. The same previews were checked without selecting operands or editing answers. Both offline models had a six-call limit, 1,024 output tokens and 45 seconds per question.

| Method | Four source rows referenced | Calls | Reported tokens | Seconds |
| --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 4/4 | 8 | 2,982 | 8.40 |
| Qwen3-1.7B | 0/4 | 8 | 2,608 | 2.91 |
| Local comparison | 4/4 | 0 | 0 | under 0.01 |

The comparison matched all four expected transitions. Timing covers the local calculation on parsed previews, excluding import and rendering. Model timing includes the CLI question. These are different operations. Complete references alone do not measure reasoning accuracy. The larger model discussed the old topic after a rename even though all four rows were cited. The smaller model published only two answers. No prompt or default behavior was changed.
