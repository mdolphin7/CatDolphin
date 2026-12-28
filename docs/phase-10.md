# Phase 10 · Local worker coordination

## Acceptance criteria

- Give two separately leased synthetic tasks to distinct local child processes. Bound input, concurrency, elapsed exchange time and reply size. Keep all ledger operations in the controller.
- Check the source, assignment, generation and evidence independently for each reply. Exchanged, stale, cancelled and duplicated replies cannot complete jobs.
- Verify that one failure leaves the other result usable. Recover a failed assignment after restart and lease expiry. Return one outcome per input without logging source text.
- Use only trusted local worker binaries and simulated clocks. No remote device, network service or external authentication is involved.

## Dispatch two local tasks

Follow the [release build instructions](../README.md#set-up-the-cli). Run this example from the repository root with a trusted binary.

~~~bash
(
  set -eu
  demo=$(mktemp -d)
  export CATD_DB="$demo/ledger"
  demo_queue() { catd queue --project "$demo" "$@"; }
  demo_queue add a 'First lookup' --due 0
  demo_queue add b 'Second lookup' --due 0
  demo_queue tick --now 0
  demo_queue tick --now 0
  demo_queue dispatch --now 1 <<'JSON'
[
  {"event":"a","attempt":1,"worker":"A","source":"workers = 42"},
  {"event":"b","attempt":1,"worker":"B","source":"workers = 17"}
]
JSON
  demo_queue get a
  demo_queue get b
)
~~~

Expect two accepted outcomes in input order and both jobs in done. Supply exactly two distinct event IDs and worker labels. The JSON input is limited to 1 MiB and each source to 64 KiB. Invalid envelopes, duplicate IDs or labels and negative clocks fail before assignment. Each item then proceeds independently. A successful command means a receipt was produced. Check both outcomes.

- **accepted** means the controller verified the evidence and completed the job.
- **assignment_error** means the controller could not bind that task. Check the source format, lease and ledger.
- **worker_error** covers process, protocol and cleanup failures. Termination may be unconfirmed.
- **rejected** means the controller refused the reply. A concurrent cancellation or retry may have changed the lease.
- **verification_error** means verification could not complete. Inspect the ledger before retrying.

The controller attempts both assignments, waits for both exchanges, then verifies each result in a separate transaction. Each child has the [same exchange and cleanup limits](phase-5.md#try-automatic-local-handoff) as a single local worker. The supplied simulated time applies throughout. Failed exchanges leave assignments available for normal lease recovery. A lost receipt can follow committed work. Inspect each job before retrying. Worker names are labels, and the local processes are trusted and unsandboxed.

## Offline acceptance

On macOS, main at 58d36b4 passed 109 Rust tests, 19 Python checks, strict Clippy and a release build with 96.75% Rust line coverage. Three simultaneous submissions produced one completion per job. The Unix regression used two child pipes on the same runtime. An oversized response failed, the peer completed, and the failed lease recovered after reopening the ledger. Separate local checks rejected exchanged, cancelled and duplicate replies. No remote connection was tested.
