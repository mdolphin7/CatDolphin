# Phase 13 · Local task entry

## Acceptance criteria

- Submit synthetic progress summaries and replies, inspect actual local CLI results and reopen a previous draft without resubmitting it.
- Preserve one run per request across lost receipts and concurrent retries. Reject malformed or unsupported requests. Keep history isolated from existing ledgers.
- Limit request size, concurrent work and subprocess time. Use only a temporary loopback listener and a trusted local binary. No external actions, model calls or permanent service.
- Measure exact results, corrections and latency on synthetic examples. Check keyboard submission, narrow layouts, history and failure messages separately.

## Local trial

Use a trusted checkout, stable Rust, a C compiler and Python 3.9 or later. Run from the repository root with Cargo's default target directory.

~~~bash
cargo build --release --locked
python3 -I ui/workbench/app.py
~~~

Open the printed HTTP address in a recent browser on this computer. Keep the terminal open. The workbench binds to a random port on 127.0.0.1. It uses only Python's standard library and the release binary from this checkout. The separate Phase 11 viewer still reads exported snapshots.

1. Enter **写一份周报 30%，65%，90%** or **report 30 65 90**. Press Ctrl+Enter or Command+Enter. Expect an English draft with a range of 30–90% and a latest value of 90%.
2. Submit **reply 82 71**. Expect the latest progress of 71% and the previous value of 82%. Reopen the first draft from history. This leaves two runs.
3. Try **report 101**. Expect an input error and no new run. Narrow the window and check that the history moves below the editor.
4. Stop the process with Ctrl+C. Close the browser tab to discard displayed drafts.

## Limits

This is a local synthetic exercise for a single trusted user. It has no authentication. Other local processes can access it. Never expose or forward the port. No real account, model or external delivery is connected. The two input patterns accept 1–12 integer percentages in chronological order. Each session allows 100 distinct request IDs. Each CLI call has an eight-second timeout. At most six connections are handled concurrently. Headers and body share a five-second read deadline. Shutdown interrupts outstanding reads and waits for any CLI work already in progress.

A new temporary ledger under the release directory has its own report and reply policies. Normal exit removes it. Forced termination may leave files behind. Tabs using the same instance share run metadata. Only the tab that received a draft keeps its text in memory until refresh. Request latency includes local HTTP and CLI work. If a result is lost, retry the unchanged input in the same tab before submitting another task to reuse its request ID.

## Offline checks

Build the release binary first. With Python 3.9+ and Node 22+, run the following from the repository root.

~~~bash
python3 -B -m unittest discover -s ui/workbench
node --test ui/workbench/history.test.cjs
~~~

## Offline acceptance

On macOS, main at 688c04f passed 113 Rust tests, 29 Python checks, seven Node tests, strict Clippy and the release build with 96.81% Rust line coverage. The HTTP exercise matched 36 synthetic reference drafts with zero corrections and rejected 48 invalid submissions. Median request time was 12.46 ms and p95 was 15.43 ms, excluding rendering. These fixed templates used no model. The in-app browser exercise on 316509e covered keyboard submission, both draft types, reopening history, an invalid request and a 375-pixel-wide layout. The subsequent request deadline change passed the HTTP suite and a foreground shutdown check with an incomplete read.
