# Phase 4 acceptance

Use synthetic events, a deterministic clock and local SQLite only. The first step covers explicit intake, inspection and pending cancellation. Verify that the same project and event ID create one task even under concurrent delivery. Conflicting labels or due times must fail. Restarts and duplicate delivery must preserve cancellation. Persist state and its journal entry together. Other projects must remain independent.

Subsequent gates require a one-shot scheduler that claims at most one due job, ordered by due time then insertion. Demonstrate lease expiry, recovery after restart, rejection of stale completions, cancellation of running work and escalation after bounded retries. No service, implicit polling loop, external action or executable payload is authorized.

## Try the local queue

Run `cargo build --release --locked` from the repository root before either example. Each example uses its own disposable ledger under target and leaves the calling shell unchanged. Neither example runs a model or external action.

```bash
(
  set -eu
  demo=$(mktemp -d "$PWD/target/queue-demo.XXXXXXXX")
  export CATD_DB="$demo/demo.sqlite3"
  export PATH="$PWD/target/release:$PATH"
  catd queue --project . add event-1 'Synthetic check' --due 100
  catd queue --project . add event-1 'Synthetic check' --due 100
  catd queue --project . cancel event-1
  catd queue --project . get event-1
)
```

Due times are nonnegative Unix seconds. A replay must match the original label and due time. The first two commands return the same pending job. The last reports cancelled with zero attempts. Cancellation returns false when no pending or running job matches. Only the add command upgrades the schema. It installs version 4, including the version 3 notes table if needed. Back up existing ledgers and stop older clients before upgrading. Earlier versions cannot reopen version 4.

Event IDs and labels are explicit, single-line text of at most 256 bytes. They and the canonical project path are stored locally in plaintext. Avoid sensitive values. Project paths are namespaces for a trusted local user and may be reused if directories move. The latest job event defines the current state. Queue events are separate from the model accounting journal. No task runner or background scheduler is started.

## One-shot lease simulation

Run this block independently from the repository root. The trusted local caller supplies a nondecreasing simulated clock with --now in Unix seconds. The CLI does not authenticate workers, enforce a globally monotonic clock or check the truth of a simulated acknowledgement.

```bash
(
  set -eu
  demo=$(mktemp -d "$PWD/target/queue-demo.XXXXXXXX")
  export CATD_DB="$demo/demo.sqlite3"
  export PATH="$PWD/target/release:$PATH"
  catd queue --project . add retry 'Simulated lookup' --due 100
  catd queue --project . tick --now 99
  catd queue --project . tick --now 100
  catd queue --project . tick --now 130
  catd queue --project . complete retry --attempt 1 --now 131
  catd queue --project . complete retry --attempt 2 --now 132
)
```

The early tick returns null. Each later tick advances at most one pending or expired job in this project, ordered by original due time and insertion ID. Only a running result grants a 30-second lease. At expiry the first attempt loses permission to complete and the next tick can grant a second attempt. The two completion calls above return false then true. Repeated acknowledgements and acknowledgements after cancellation return false. Expiry of the second attempt moves the job to review when selected again. No retries happen without a tick. Review records the need for manual attention locally and sends no message. Cancel invalidates a running lease without signalling any process. No task payload is executed.

## Offline acceptance result

At ab29d97, the macOS build passed 84 Rust tests and 19 Python checks with 96.77% Rust line coverage. Replaying both examples in either order and the lease example alone left a pre-existing synthetic default ledger byte-identical. Timed-out attempts were rejected, the current attempt completed once and a separate task reached review after two expiries. This covers the simulated queue milestone only. No daemon or worker executes labels.
