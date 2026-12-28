# Ask about one file

Give CatDolphin a question and one local text file. To search two to four files in a shared session, see [cross-file questions](phase-15b.md). The model chooses what to inspect in a bounded loop. The host attaches the numbered source excerpts to the final answer so you can check the reasoning yourself.

## Try it

Start a trusted OpenAI-compatible server with a local instruction model that supports JSON object responses. For example, if Ollama already serves a model named qwen3:8b on the default port, run this from the repository root.

```bash
cargo run --locked -- ask "What must happen before a parent can finish?" --file README.md --model qwen3:8b
```

Supply your own model name and use `--port` if needed. The endpoint is fixed to HTTP on 127.0.0.1, port 11434 by default, at `/v1/chat/completions`. The client ignores proxy settings, rejects redirects and sends no API keys. Use a service you trust. The service can log requests or forward them elsewhere. Anyone able to read local command arguments may see your question. The selected file, including the target of any symlink, must be safe to share with that service.

If you have no model installed, `cargo test --locked --test ask` runs the protocol tests against a temporary loopback server with scripted responses.

## Protocol

The first request contains the question and tool instructions. The server returns a JSON string in `choices[0].message.content`. If the server supplies `finish_reason`, it must be `stop`. The host records reported usage but rejects truncated or filtered choices before acting on them, even when the JSON is complete. The following example takes two turns.

```json
{"action":"find","needle":"timeout_secs"}
```

For a matching line 12, the host returns a numbered excerpt to the model. The model can inspect more lines with `{"action":"read","start":12}` or answer using that evidence.

```json
{"action":"answer","text":"The timeout is configurable.","lines":[12]}
```

- Only the caller chooses a path. The controller takes one snapshot of a regular UTF-8 file up to 256 KiB. The model can inspect any part of it, but cannot request a different file, write files, or run commands.
- Ordinary questions show up to eight lines per page and at most 512 Unicode characters per line. Search is literal and case-sensitive. On long lines the excerpt can start at the match. Citations refer to the most recently returned excerpt for a line.
- Ordinary questions can receive [lookup hints](phase-15.md) after an empty initial search or when a visible value names a unique unseen assignment. The model must still request the line before citing it.
- The host rejects missing, blank and unobserved citations. A valid citation proves that a line was shown. Check whether the quoted evidence supports the claim.
- Defaults are six calls and 90 seconds for the loop. Use `--max-steps` (1–12) and `--timeout-secs` (1–600). The timeout bounds model requests across the loop. File loading, SQLite lock waits and cleanup can take additional time. The client requests 512 output tokens per call and rejects response bodies over 64 KiB. These limits do not enforce a provider billing cap.
- Ctrl+C during a request cancels the local run. A disconnected server may keep generating. A killed process can leave an unfinished run. After confirming it stopped, close it using `catd finish ID cancelled`.

## Usage accounting

Use `--json` for the run ID, step count, number of attempts without complete usage, answer and evidence. Both `prompt_tokens` and `completion_tokens` must be present and non-null for a response to contribute to totals. Zero counts are valid. Missing either counter leaves the whole response unreported, even if the other counter is known. The answer can still be used. If cache details are absent the recorded cached count defaults to zero. Cost stays unpriced.

Each decoded response without complete usage produces a `usage_missing` event before the next model request. Committed events survive even if the process exits before the run is closed. Inspect the per-run and aggregate `unreported_calls` in `catd status --json`. This count is separate from reported calls with unknown prices. An optional summary on a finish event is a total. The ledger takes the larger of the summary and observed gap count to avoid double counting. Close older clients before upgrading. After the first missing usage event or positive gap summary, older clients will refuse to reopen this ledger. A [dispatched attempt](phase-39.md) interrupted before decoding counts as unreported unless a complete stream report was already decoded. A hard process exit can still prevent recording.

The CLI records the label `ask` and model usage without saving questions, file paths, answers or excerpts in the ledger.

## Streaming and output budgets

```bash
catd ask "Where is the timeout defined?" --file src/ask.rs --model qwen3:8b --stream --max-output-tokens 768
```

Use `--stream` with a server that supports OpenAI chat SSE and `stream_options.include_usage`. CatDolphin parses a single choice at index zero incrementally, accepts LF and CRLF frames, and requires both a stop reason of `stop` and the terminal `[DONE]` event. The CLI prints only the final result after checking citations. It never runs partial actions or prints unverified deltas. The 64 KiB response limit includes event framing. A clean EOF without the terminator or a malformed later event fails the run and retains any already decoded usage report. A parser error before the first report records a usage gap. A decoded report is retained if a later timeout, transport failure or Ctrl+C interrupts the stream.

`--max-output-tokens` shares an output allowance across all calls. The next request asks for at most 512 tokens or the remaining allowance, whichever is smaller. A missing completion count consumes the full request allowance for budgeting only. If the server reports an overrun, the CLI records reported usage and fails before applying the action. This limit relies on the server honoring the request and excludes input tokens. The default allows 512 tokens per step.

## Propose a small edit

```bash
catd ask "Suggest a clearer title" --file README.md --model qwen3:8b --propose --json
```

In this mode the model must read or find the affected lines before proposing a single replacement. Both tools share a budget of 4,096 source characters per page. A long line that fits on a fresh page is shown in full, with later hits deferred to the next page as needed. Lines over 4,096 characters are excerpted and cannot be replaced. The host rejects unseen or truncated lines, unchanged replacements, and a file whose content differs when reread before reporting. Both the original inclusive range and its replacement are limited to 1–8 lines. A replacement line may contain tabs but no other control characters.

The response includes the model's explanation in `text`, the original numbered lines in `evidence` and the proposed lines in `replacement`. The text view is a preview. Use JSON for exact indentation and review against the current file before editing. No edit is applied and no code is executed. A successful proposal establishes that the range matched the snapshot at verification time. It does not test the proposed behavior or prevent later changes.

Use separate files for input, the ledger and redirected output. Before opening SQLite the CLI checks whether the source identifies the ledger or one of its journal, WAL or shared-memory files, including hard links. Both the supplied ledger name and its resolved target are checked. Unresolved ledger symlinks are rejected. Help redirected to a file is withheld if a supplied `--file` path cannot be identified or points to the destination. It checks stdout and stderr against the source before setup, on the open snapshot and before publishing. On a parse error, diagnostics go to a redirected file only when the CLI identifies a command other than ask. Diagnostics are also withheld if the source might refer to that file. An absent source can still be reported to a separate log. These checks do not prevent the shell from truncating a file before startup or concurrent filesystem changes after a check.

Each proposal includes a `source_sha256` digest of the exact source bytes, including line endings. The CLI prepares the output in memory, takes a nonblocking shared lock on the original file, checks its identity, size, modification time and bytes, then holds the lock through the output flush. A changed source or lock failure prevents publication. The CLI targets three seconds for stdout and 250 ms for diagnostics. After a deadline the CLI retries cancellation for up to 100 ms. If the OS ignores cancellation, the caller proceeds to ledger cleanup and exits. A pending write can still complete during cleanup, with the source lock held. The Unix CLI temporarily reserves SIGURG during output to interrupt stalled writes without changing shared descriptor flags. Linux and macOS reject PTY master output to avoid sending input to a paired terminal. The lock stays held until writing stops. Discard partial output on failure. Ordinary questions release the file handle before inference. The ledger records the outcome after output, so always check the exit status as well as stdout.

The lock coordinates cooperating writers only. A path can still be renamed, and a process ignoring advisory locks can still write. The filesystem, stdout and SQLite cannot commit atomically together. Before applying a proposal, recheck the source digest under your own write coordination and discard stale results.

### Verify JSON syntax before returning a proposal

```bash
catd ask "Fix the trailing comma" --file config.json --model qwen3:8b --propose --check-json --json
```

With `--check-json`, CatDolphin assembles the entire proposed document in memory and parses it with serde_json. An invalid proposal can trigger one correction within the existing time, call and output budgets. Only a generic error and its line and column are added to the conversation. The next proposal still targets the original file. A second validation failure ends the run without printing the invalid proposal.

Success includes `"verification":"json_syntax"`. This verifies parseability under serde_json's numeric and nesting limits. It does not check schema, duplicate keys or intended behavior. The source file remains unchanged.

## Inconsistent provider counters

Malformed counters, multiple non-null usage reports in a single completed stream, or a cached count above the input count fail the run before a tool executes. A decoded invalid report is journaled as `usage_missing` with `invalid: true`. In status, `invalid_calls` is a subset of `unreported_calls`. These observations contribute no tokens or prices. Missing fields alone still allow an answer. An undecodable envelope records missing usage without claiming that the counters were invalid.

## Search pages

Both read and find return a page with at most eight matching lines. A find call can include a 1-based, inclusive `start`. It defaults to 1. For example, after receiving `"next_start":15` the model can ask for the next page with the same literal search term.

```json
{"action":"find","needle":"timeout_secs","start":15}
```

The host returns `matches`, `total_lines`, `has_more` and `next_start`. The cursor points to the next matching line, or null at the end. Looking ahead for a cursor does not reveal that line's text or make it eligible for citation. The file snapshot stays fixed across pages. Each additional request consumes the same run budget. The model decides whether to request more evidence.

## Require a literal answer

For an exact quote or value, add `--verbatim`. The full nonblank answer, including any leading and trailing spaces, must occur as a case-sensitive substring in at least one cited excerpt. The CLI checks the raw text before display and emits `"verification":"literal_match"` in JSON on success. Terminal output replaces control characters such as tabs with spaces and flags a sanitized answer. Use the decoded JSON text field for the exact match. If the check fails, usage is still recorded and no answer is printed. This option conflicts with `--propose`.

This is a literal check only. A substring can match part of a longer number or an unrelated field. It cannot verify a claim such as which entry is the last one. Use the evaluation harness or a task-specific check for that.

Use [repository lookup](phase-17.md) to search a trusted Git snapshot by symbol or error without choosing individual files.
