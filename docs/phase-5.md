# Phase 5 acceptance

Simulate two workers locally using an explicit synthetic numeric setting. Pin the controller's input and assignment before receiving a reply. The controller must verify the value, original line and excerpt without trusting the worker to select the source, project or task. Require the assigned worker, job ID and current unexpired attempt. Cancellation, stale replies, changed input and replay must never complete a job. Two racing replies may produce only one completion. Verify recovery after restart and rollback after journal failure. Use no remote transport, real business data, external service or executable task.

## First local simulation

Use a fresh ledger and a release build. This example supplies the reply manually, with the ID from the first job in the new ledger. It does not start a worker.

```bash
(
  set -eu
  demo=$(mktemp -d "$PWD/target/worker-demo.XXXXXXXX")
  export CATD_DB="$demo/demo.sqlite3"
  queue_demo() { target/release/catd queue --project "$demo" "$@"; }
  queue_demo add task 'Synthetic lookup' --due 10
  queue_demo tick --now 10
  printf 'workers = 42' | queue_demo assign task --worker A --attempt 1 --now 11
  printf '%s\n' '{"source":"workers = 42","reply":{"job_id":1,"worker":"A","attempt":1,"line":1,"excerpt":"workers = 42","answer":"42"}}' | queue_demo verify task --now 12
  queue_demo get task
)
```

Only a trusted local controller should assign work or supply the clock and project. Use the same nondecreasing simulated clock as Phase 4. Assignment requires one unambiguous workers setting with a single space on each side of the equals sign and one to six ASCII digits. The controller supplies up to 64 KiB of synthetic UTF-8 on stdin. Verification takes a JSON envelope of up to 512 KiB. Supply the exact same source including line endings and the simulated worker reply. The controller checks the original source digest and recomputes the exact answer and evidence using a fixed grammar, independent of learned rules. A malformed input exits with an error. A mismatched reply returns accepted=false without completing work.

The first assignment upgrades the ledger to version 5. Close older clients and back up existing ledgers first. Worker IDs and source digests persist, but the input and answer text do not. Avoid private data, including in labels. The worker name is not authentication. After assignment the simple complete command cannot finish this job, even after expiry. Assign each new attempt explicitly using the original source. A receipt timeout can occur after a transaction commits. Inspect the job before retrying. No remote access, task execution or delivery guarantee is provided.
