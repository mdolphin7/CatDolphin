# Phase 8 · Shared execution engine

## Acceptance criteria

- Drive file questions and isolated repairs through one model turn API. Bound requests and cumulative output per run. Record usage before exposing an action to a task.
- Verify with synthetic loopback responses that a retry sees only the remaining allowance. Missing completion counts consume the requested cap. Excess usage remains visible and cannot authorize an action.
- Preserve existing cancellation, sandbox, citation and checkout tests. Keep task permissions and final verification outside the model client.
- Exercise a third, multi-source task using only explicitly selected inputs. Require independently checkable evidence from each source.

## First increment

The shared session handles model turns for ask, teach lookups and repair. Each teach lookup has its own run. Deadlines and interruption remain task-specific. The session bounds requested completion tokens. Input tokens and wall time are separate. On macOS, main at 86e8f7a passed 101 Rust tests and 19 Python checks with 96.43% Rust line coverage. Scripted repairs confirmed decreasing request caps and stopped before a fourth attempt when the allowance ran out.

## Compare two selected lines

After [CLI setup](../README.md#set-up-the-cli), use a trusted loopback model as described in the [ask guide](ask.md). Substitute the local model name and port. Both files must be safe to share with that service.

~~~bash
(
  set -eu
  demo=$(mktemp -d)
  export CATD_DB="$demo/ledger"
  printf 'limit = 7\n' > "$demo/before"
  printf 'limit = 17\n' > "$demo/after"
  catd ask 'Copy the entire limit line.' --compare --file "$demo/before" --file "$demo/after" --model local --port 11434 --max-steps 3 --max-output-tokens 512
  catd status
)
~~~

The host captures both UTF-8 files before the first request, up to 256 KiB each. Each child starts a separate conversation. Step, time and output allowances apply per file, so the example permits six calls and 1,024 output tokens in total. Each answer must reproduce one complete observed line including whitespace, excluding its line ending. A truncated excerpt cannot support a comparison. Memory and edits are disabled.

The JSON result lists both child answers in input order with snapshot digests, line numbers and excerpts. Expect same_text to be false here. It compares the selected lines literally. It cannot establish that the model picked the most relevant line or that the files stayed unchanged. If either lookup fails, no comparison is published. The ledger retains completed work and reported usage.

For an offline exercise, run cargo test --locked --test ask comp from the repository root. The scripted loopback replies require no installed model.

## Offline acceptance

On macOS, main at 77d4c6f passed 103 Rust tests, 19 Python checks, strict Clippy and a release build with 96.43% Rust line coverage. Three scripted comparisons verified six digests, twelve accounted calls and no source text in events. Regression tests rejected partial, truncated and unseen lines. These checks cover the execution protocol and literal comparisons. They do not measure model judgment.
