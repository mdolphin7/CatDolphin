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
  catd skill evaluate n --project "$demo" <<'JSON'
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
  printf 'n: 8\n' | catd skill run n --project "$demo"
)
~~~

Expect three correct results out of four for the active rule and four for the candidate. Each correct abstention counts once. Eligibility requires at least one positive hit by the active rule, more positive hits by the candidate and correct abstention on every negative control. Other positive cases may still be missed. The final lookup still returns a null hit. The candidate tries the existing rule first and falls back to the inferred separator on a miss. Only the three existing numeric setting formats are supported.

Supply 2–64 positive checks and 1–64 negative controls. Each source must be distinct after trimming and normalizing CRLF to LF and fit in 64 KiB. The CLI accepts at most 256 KiB of JSON. Positive labels must match a supported numeric lookup. Negative controls specify where a hit is unwanted. The caller is responsible for representative examples. Promotion and rollback of extensions remain pending.
