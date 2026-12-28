# Phase 39 · Account for interrupted model requests

## Acceptance criteria

- Record one usage observation per dispatched request, including failures, timeouts and Ctrl+C. Preflight failures, exhausted budgets and cancelled work before dispatch must not create a call.
- Preserve completed reports from streaming responses even if the stream stalls or breaks. Keep malformed counts distinct from absent usage. Never act on an incomplete response or charge twice.
- Check call IDs, replay and restart, nested teaching, reviewed changes and single and batch repairs. Keep prices, cached counts, existing limits, schema and execution authority unchanged.
- Reproduce the four-request accounting gap and compare ordinary offline runs on both available models with earlier measurements.

## Accounting boundary

An attempt begins when the client hands a constructed request to the HTTP transport. This includes connection failures. It does not imply the provider received, processed or billed the request. A rejected preflight, exhausted token budget or cancellation before dispatch leaves the count unchanged.

The CLI journals measured usage, missing usage or invalid usage under the original run and step IDs. A decoded stream report survives later transport errors, size-limit failures, timeout or cancellation. A partial frame alone supplies no counts. No incomplete response authorizes an action. A hard kill, storage error or crash before the ledger write can still leave a gap.

In status and replay, calls plus unreported_calls counts attempts. Invalid calls are included in unreported_calls. Cached tokens are included in input. Unknown prices remain unpriced. Existing ledgers and finish summaries remain readable. Historical gaps cannot be reconstructed from absent events.

## Offline checks

A synthetic loopback trial issued four requests across four change questions. One had measured usage, one lacked usage, one timed out and one was interrupted after acceptance. Before the change the latter two were absent. The updated ledger showed one measured and three unreported calls, with the same seven input and three output tokens. Additional checks covered incomplete SSE frames, interruption after a decoded stream report, inconsistent cached input, premature socket closure and oversized tails.

The [change question comparison](phase-38.md) repeated three current-only and three paired questions per model. The same answers, rejections, reported tokens and calls were observed without manual corrections. Qwen3-4B-Instruct-2507 published six answers using 12 calls and 3,527 tokens in 10.64 seconds, previously 10.66. Qwen3-1.7B published three answers using 12 calls and 3,113 tokens in 3.84 seconds in both runs. These single trials check compatibility only.
