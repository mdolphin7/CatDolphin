# Phase 9 · Evaluate candidate skills

## Acceptance criteria

- Derive an inactive candidate from three explicitly supplied synthetic numeric lookup examples. Never scan personal content or persist the examples.
- Score the current project skill and its proposed extension on the same independent cases. Require exact answers and line numbers, successful negative controls, retained coverage of the current skill and strictly fewer corrections.
- Require explicit promotion, reject stale or mismatched evaluations and support one-step rollback. Verify project isolation and restart. Deterministic evaluation and reuse must add no model calls.

## Try a read-only evaluation

After [CLI setup](../README.md#set-up-the-cli), run this in the same POSIX shell. The first command learns an existing format. The evaluation then tries adding a colon format without changing the saved skill.

~~~bash
(
  set -eu
  demo=$(mktemp -d)
  export CATD_DB="$demo/ledger"
  printf '%s\n' '[{"source":"n=1","line":1,"answer":"1"},{"source":"n=2","line":1,"answer":"2"},{"source":"n=3","line":1,"answer":"3"}]' | catd skill learn n --project "$demo"
  trial=$(cat <<'JSON'
{
  "training": [
    {"source":"n: 4","line":1,"answer":"4"},
    {"source":"n: 5","line":1,"answer":"5"},
    {"source":"n: 6","line":1,"answer":"6"}
  ],
  "held_out": [
    {"source":"n=7","line":1,"answer":"7"},
    {"source":"other=1\nn: 8","line":2,"answer":"8"}
  ],
  "negative": ["n: 9\nn=10", "old_n: 11"]
}
JSON
  )
  printf '%s\n' "$trial" | catd skill evaluate n --project "$demo"
  printf 'n: 8\n' | catd skill run n --project "$demo"
)
~~~

Expect three correct results out of four for the active rule and four for the candidate. Each correct abstention counts once. Eligibility requires at least one positive hit by the active rule, more positive hits by the candidate and correct abstention on every negative control. Other positive cases may still be missed. The final lookup still returns a null hit. The candidate tries the existing rule first and falls back to the inferred separator on a miss. Only the three existing numeric setting formats are supported.

Supply 2–64 positive checks and 1–64 negative controls. Each source must be distinct after trimming and normalizing CRLF to LF and fit in 64 KiB. The CLI accepts at most 256 KiB of JSON. Positive labels must match a supported numeric lookup. Negative controls specify where a hit is unwanted. The caller is responsible for representative examples.

## Promote and roll back

To try promotion, insert the following block before the final closing parenthesis in the demo. Inspect the score first. If eligible, paste its evaluation_id at the prompt. Only use synthetic trial data.

~~~bash
  printf 'Evaluation ID to promote > '
  read -r id
  printf '%s\n' "$trial" | catd skill promote n --project "$demo" --evaluation "$id"
  printf 'n: 9\n' | catd skill run n --project "$demo"
  printf 'n=9\n' | catd skill run n --project "$demo"
  catd skill rollback n --project "$demo"
  printf 'n: 9\n' | catd skill run n --project "$demo"
~~~

Both lookups should return 9 after promotion. After rollback the colon lookup should miss. Each promotion retains one previous rule, including any earlier fallbacks. Relearning an already supported format preserves the rule and its history. Use the updated CLI for all readers and writers. Older versions cannot interpret combined formats.

Promotion reruns evaluation and checks the saved rule again inside the write transaction. The ID identifies the canonical project path, field, rule including history, and parsed trial. Identical content gives the same ID, including after restoring identical state. It provides no authentication. Keep IDs private. Only the ordered separators and one predecessor are saved. The ledger stores no trial data or evaluation ID.

## Offline acceptance

On macOS, main at 201d9f0 passed 106 Rust tests, 19 Python checks, strict Clippy and the release build with 96.55% Rust line coverage. Across fresh CLI processes, the original rule scored 10/16, the promoted rule 16/16 and the restored rule 10/16. All six ordered format changes accepted partial improvements and rejected regressions on controls. Concurrent promotion produced one winner. These results cover synthetic numeric settings only.
