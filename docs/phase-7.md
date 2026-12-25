# Phase 7 offline delegation

## Acceptance criteria

- Require explicit per-project limits for two local workflows, drafting a report and drafting a reply from synthetic numeric observations. Reject missing permission, excess input and unsupported workflows. Revocation must survive restart.
- Record each decision, workflow, request identifier, policy revision and outcome atomically. Never persist raw observations or draft text. A duplicate request must not create another run, even under concurrent delivery. Reject conflicting reuse of an identifier.
- Verify decisions after restart and confirm the dashboard reflects the runs without inventing token usage. Use no model, network or external action.

## Try policy storage

This first step stores limits only. It cannot create or send drafts. Use a fresh ledger and an existing project directory.

~~~bash
(
  set -eu
  export CATD_DB="$(mktemp -d)/demo.sqlite3"
  catd policy --project . report
  catd policy --project . report --limit 3
  catd policy --project . reply
  catd policy --project . report --limit 0
  catd policy --project . report
)
~~~

A missing policy returns revision 0 and limit 0. A positive limit allows up to 100 observations per draft depending on the selected value. Setting zero disables that workflow. Each change appends a revision. Repeating the current value keeps its revision. The ledger stores canonical directory paths, so a replacement directory at the same path inherits the policy. Revoke limits before reusing paths. The local ledger owner is trusted.
