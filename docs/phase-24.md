# Phase 24 · Reviewed repair batches

## Acceptance criteria

- Select two to eight distinct task names from one immutable operator plan. Reject duplicate or unknown selections before running any task. Preserve single-task behavior and all plan checks.
- Execute in order with one bounded model session per task. Each repair starts from the pinned commit. Report elapsed time, outcomes, retries and measured usage, including failed tasks and missing counts. Never include other ledger runs or add cached tokens twice.
- Keep one parent and independent child runs. Suppress failed patches, return a nonzero exit on partial failure, stop scheduling on interruption and never write back a patch.
- Verify mixed outcomes, isolation, stale input, retries, budget exhaustion and cancellation. Exercise both trusted offline models on the same synthetic project tasks.

## Run multiple tasks

Use the [reviewed external plan and trusted synthetic fixture](phase-20.md) on Linux or macOS with a working sandbox and a local model.

~~~bash
catd --json repair rollover --also steps --plan-stdin --repo /absolute/path/to/fixture \
  --model candidate --port 18153 --attempts 4 --max-output-tokens 1024 --timeout-secs 45 < reviewed.json
~~~

Repeat `--also` up to seven times. Each task gets its own limits, visible tests and independent checks. The example permits eight calls and 2,048 completion tokens across two tasks. Patches are separate proposals against the same commit. Check [patch_overlaps](phase-42.md) before reviewing them together. By default no patches are combined. For two functions in one module, opt into [pair verification](phase-43.md). Rerunning starts fresh.

Batch output is always JSON. Inspect each task's state and receipt even on a nonzero exit. A failed repair leaves a null receipt and the next task can run. Ctrl+C during a repair cancels it and skips remaining tasks. A failed final HEAD check suppresses the report. Child states track verification, the parent tracks the overall result including delivery.

Each failed task has a host-defined failure_reason. Codes identify the stage (selection, baseline, model, verification), missing_usage, timeout, output_budget or attempt_budget. Successful and cancelled tasks have a null reason. Raw errors and test diagnostics stay out of the report.

Usage includes failed attempts. Cached input is part of input. Unreported calls include attempts interrupted before decoding a reply. They have unknown cost and token counts. Retries count attempts after the first per task. Elapsed milliseconds include verification and exclude model startup. Task names and patches appear in the report only. Protect the report like source code.

## Offline trial

One run per model on the same three known tasks from Phase 20 used the example limits per task. No manual corrections were made. Both checkouts remained clean and the totals matched the ledger.

| Model | Verified | Calls | Retries | Input + output tokens | Elapsed |
| --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 3/3 | 5 | 2 | 1,280 | 3.57 s |
| Qwen3-1.7B | 2/3 | 8 | 5 | 2,297 | 3.36 s |

The smaller model exhausted its attempts on step count. The batch returned a failure exit code and two verified patches. These small trials check orchestration only. Each task still permits one Python return-line edit.
