# Phase 5 acceptance

Simulate two workers locally using an explicit synthetic numeric setting. Pin the controller's input and assignment before receiving a reply. The controller must verify the value, original line and excerpt without trusting the worker to select the source, project or task. Require the assigned worker, job ID and current unexpired attempt. Cancellation, stale replies, changed input and replay must never complete a job. Two racing replies may produce only one completion. Verify recovery after restart and rollback after journal failure. Use no remote transport, real business data, external service or executable task.

## First local simulation

Run `cargo build --release --locked` from the repository root and use a fresh ledger. This example supplies the reply manually, with the ID from the first job in the new ledger. It does not start a worker.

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

## Automatic local handoff acceptance

The controller must send one bounded synthetic task to a separate local process, collect its reply and independently verify that reply against the original source and assignment. Only the controller opens the ledger. The child must never interpret a label, file path or worker name as a command. Reject mismatched generations and worker names even if a different attempt begins during handoff. Preserve cancellation and timeout recovery with no external transport.

The merged manual verifier at d80f307 passed 87 Rust tests and 19 Python checks on macOS with 96.74% Rust line coverage. In a separate two-process synthetic replay the controller rejected a late reply and a wrong answer, then accepted exactly one of two concurrent identical replies.

## Try automatic local handoff

Build with cargo build --release --locked from the repository root. Use only a trusted binary in a directory you control. This example creates a fresh test ledger and does not require a model.

```bash
(
  set -eu
  demo=$(mktemp -d "$PWD/target/dispatch-demo.XXXXXXXX")
  export CATD_DB="$demo/demo.sqlite3"
  queue_demo() { target/release/catd queue --project "$demo" "$@"; }
  queue_demo add sample 'Synthetic lookup' --due 10
  queue_demo tick --now 10
  printf 'old_workers = 2\nworkers = 137' | queue_demo assign sample --worker B --attempt 1 --now 11 --local
  queue_demo get sample
)
```

The controller runs the same executable with the fixed worker subcommand in an empty temporary directory using a cleared environment. The child reads one JSON object from stdin containing job_id, attempt, worker and source. It emits a candidate reply with a one-based line, excerpt and answer. It never opens a ledger. The controller keeps the original input, checks the report against the requested assignment and runs the same verifier as manual submission. The example should return accepted=true with answer 137 on line 2, then state done.

The local exchange is limited to five seconds and a 4 KiB reply. On timeout or a pipe failure the controller tries to terminate and reap the child before returning. Cleanup has an additional two-second budget. A cleanup timeout means termination was not confirmed. A worker failure leaves the assignment in place for cancellation or normal lease recovery. The simulation uses the supplied clock value for both assignment and verification. Another process can still cancel or advance the attempt during the exchange. This is a trusted child process with no sandbox or network protocol. Worker names do not establish identity. Do not use this simulation for external or privileged actions.

## Local acceptance

On macOS, main at 196b84d passed 90 Rust tests, 19 Python checks and the release build with 96.43% Rust line coverage. The example returned 137 on line 2 and ended in done. The regression suite verified cleanup after a timeout and oversized output, retry after lease expiry and rejection of the original reply. This completes the offline simulation scope. Network transport and remote identity remain untested.
