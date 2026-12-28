# Phase 12 · Offline workflow batches

## Acceptance criteria

- Validate the entire synthetic batch before creating runs. Reject unsupported kinds, duplicate IDs, unexpected fields and invalid percentages.
- Route summaries to report drafts and questions to reply drafts. Keep project selection and permissions under caller control. Never send messages or contact a model.
- Return ordered outcomes, including policy denials, conflicting retries and changed permissions. Reuse the original run after an identical retry, including after restart or concurrent submission.
- Verify dashboard accounting and recovery after a storage error. Persist no source arrays or draft bodies.

## Try two synthetic events

Follow the [CLI setup](../README.md#set-up-the-cli) and run this in the same POSIX shell. Before using an existing ledger, close older clients and back it up. A recorded decision, including denial, upgrades older ledgers to version 7.

~~~bash
(
  set -eu
  demo=$(mktemp -d)
  export CATD_DB="$demo/ledger"
  catd policy --project "$demo" report --limit 3
  batch_demo() {
    catd batch --project "$demo" <<'JSON'
[
  {"id":"weekly_1","kind":"progress_summary","values":[30,65,90]},
  {"id":"question_1","kind":"progress_question","values":[65,90]}
]
JSON
  }
  batch_demo
  batch_demo
  catd decision --project "$demo" question_1
  catd dashboard --project "$demo"
)
~~~

Expect a report draft and a denied reply in input order on both calls. Only two runs appear. A successful batch command means receipts were produced. Inspect each status before using its result.

- **drafted** includes the run ID and local draft text. No message is sent.
- **denied** includes the failed run ID. The project policy is missing, disabled or too restrictive.
- **conflict** means an ID was reused for different values or a different workflow.
- **policy_changed** means the original decision was recorded under another policy revision. Submit a new ID for a new decision.

The CLI reads one JSON array of 1–8 objects, up to 8 KiB in total. Each ID must contain 1–48 lowercase ASCII letters, digits or underscores. IDs share the [draft request namespace](phase-7.md) within the project. Use non-sensitive IDs. Each event supplies 1–100 whole percentages in chronological order, each from 0 to 100. Only the two event kinds above are supported.

Validation precedes all decisions. Each event checks its current policy and commits independently. A storage error stops processing. Earlier decisions can survive an error or lost output. Retry the same batch with the original IDs and inspect individual decisions. This adapter handles local templates only.

## Offline acceptance

On macOS, main at 6547e72 passed 113 Rust tests, 19 Python checks, four Node tests, strict Clippy and a release build with 96.81% Rust line coverage. The release CLI matched the expected outcome for 16 valid and 464 invalid synthetic batches. Concurrent delivery reused both run IDs. A simulated failure on the second event left the first decision intact and retry completed the second. These local templates do not send messages or use a model.
