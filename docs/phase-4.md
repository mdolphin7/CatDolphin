# Phase 4 acceptance

Use synthetic events, a deterministic clock and local SQLite only. The first step covers explicit intake, inspection and pending cancellation. Verify that the same project and event ID create one task even under concurrent delivery. Conflicting labels or due times must fail. Restarts and duplicate delivery must preserve cancellation. Persist state and its journal entry together. Other projects must remain independent.

Subsequent gates require a one-shot scheduler that claims at most one due job, ordered by due time then insertion. Demonstrate lease expiry, recovery after restart, rejection of stale completions, cancellation of running work and escalation after bounded retries. No service, implicit polling loop, external action or executable payload is authorized.

## Try the local queue

Build the release CLI from the repository root. This example uses a disposable ledger and runs no model or external action.

```bash
export CATD_DB="$(mktemp -d)/demo.sqlite3"
export PATH="$PWD/target/release:$PATH"
catd queue --project . add event-1 'Synthetic check' --due 100
catd queue --project . add event-1 'Synthetic check' --due 100
catd queue --project . cancel event-1
catd queue --project . get event-1
unset CATD_DB
```

Due times are nonnegative Unix seconds. A replay must match the original label and due time. The first two commands return the same pending job. The last reports cancelled with zero attempts. Cancellation returns false when no pending job matches. Only the add command upgrades the schema. It installs version 4, including the version 3 notes table if needed. Back up existing ledgers and stop older clients before upgrading. Earlier versions cannot reopen version 4.

Event IDs and labels are explicit, single-line text of at most 256 bytes. They and the canonical project path are stored locally in plaintext. Avoid sensitive values. Project paths are namespaces for a trusted local user and may be reused if directories move. The latest job event defines the current state. Queue events are separate from the model accounting journal. No task runner or background scheduler is started.
