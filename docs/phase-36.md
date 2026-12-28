# Phase 36 · Start and watch a reviewed batch from one terminal

## Acceptance criteria

- A single foreground command runs exactly one explicitly selected synthetic batch using a plan on stdin. The terminal selects the project, tasks, loopback model and budgets. The browser can only observe sanitized frames.
- Use a new private ledger, keep JSON output separate from the URL, sample at a bounded rate and confirm terminal status from the ledger after the CLI exits. Preserve partial failures and cancellation. Clean up temporary state and owned processes.
- Test delayed start, invalid authorization, unreachable model, failed checks, cancellation and shutdown. Compare reported tokens and final totals in WebKit with both local offline models. Preserve static and piped use.

## Run from the checkout

Build the [release CLI](../README.md#set-up-the-cli) and use a trusted synthetic repository, a working [sandbox](repair.md), Python 3.9 or newer on macOS or Linux and a trusted offline model. Supply a [reviewed external plan](phase-20.md) on standard input. Keep the output private and outside the fixture.

~~~bash
python3 -EsB ui/workbench/run_batch.py rollover steps \
  --repo ./fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 \
  < reviewed.json > batch.json
~~~

Open the loopback URL printed on stderr. The operator's command starts the work after five seconds even if nobody opens the page. Use --delay 0 through 10 to adjust this interval. The page shows only the [sanitized session](phase-35.md), with one root and numbered repair children. No request starts work. Closing the tab leaves the batch running. The CLI writes the final report to stdout. Inspect it with the [offline explorer](phase-34.md) for names and per-attempt details. Failed tasks can yield a partial report and a nonzero exit code.

Select two to eight distinct tasks. Limits apply per task. The combined time allowance must fit within 240 seconds in this wrapper. The watcher samples roughly every 400 ms and reads a final snapshot after the child exits. The host allows 20 extra seconds for finalization before interrupting the child. Ctrl+C during execution requests cancellation. The final page remains available for 30 seconds by default. Set --linger from 0 to 180 seconds, or press Ctrl+C during that interval to close it. An interruption can leave a shorter viewing interval or no report. The temporary ledger is removed on normal shutdown. This mode does not retain experience or apply patches.

## Local verification

Four synthetic tasks with guard clauses, shared policies and independent downstream checks ran without manual corrections. WebKit showed one active root and one active child, then a closed ledger matching the terminal report. Qwen3-4B-Instruct-2507 verified 4/4 using 2,494 reported tokens in 5.68 seconds. Qwen3-1.7B verified 0/4 using 5,604 tokens in 4.20 seconds. Both matched the [earlier results](phase-30.md) at the same budgets. In an interrupted run the viewer showed cancellation and the ledger counted one unreported call. Times exclude the display intervals and model startup.

For exactly two tasks, [watch pair verification](phase-52.md) with the explicit terminal flag `--verify-pair`.
