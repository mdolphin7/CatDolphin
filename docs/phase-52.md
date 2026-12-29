# Phase 52 · Watch two repairs through integration

Run this command from the checkout with the release CLI, a working [sandbox](repair.md), a trusted offline model and a reviewed synthetic [cross-file plan](phase-46.md). Keep the output private and outside the fixture.

~~~bash
python3 -EsB ui/workbench/run_batch.py packing shipping --verify-pair \
  --repo /absolute/path/to/fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 \
  < reviewed.json > pair.json
~~~

Open the temporary loopback URL printed on stderr. The terminal starts the work even if the page stays closed. The browser can observe the parent and numbered children, their states and token counts. It cannot select tasks, change authorization or retrieve the report. The URL expires when the wrapper exits. See [watched batches](phase-36.md) for display intervals and cancellation.

For cross-file repairs, optionally [check integration inputs before model calls](phase-75.md).

## What to check

- Select exactly two distinct reviewed names. Different source files also require a matching integration object on stdin. List any [shared policy and private workflow modules](phase-47.md) explicitly. Two functions in a single file use the existing [same-file rules](phase-43.md).
- Check the [final batch result](phase-53.md) even when both children succeed. A failed parent alone cannot identify the cause. Inspect the terminal exit status and the integration field in the JSON report. Cancellation or a changed HEAD can leave no report.
- Review the combined patch only after a successful exit and passing integration. The terminal receives the full report. For a local summary, open the saved JSON in the [offline Run explorer](phase-49.md). No patch is written to the checkout.

The wrapper forwards the terminal flag to the CLI and leaves the reviewed plan on stdin. The ordinary batch path remains unchanged. The wrapper retains its 240-second total task allowance and 20-second finalization margin. The integration check uses time left within the pair's budget.

## Offline comparison

Two synthetic workflows used a shared policy, four individual suites, one integration suite, a private caller and 100 unrelated modules. The freight conflict changed one expected total. The storage case exercised different functions and positions. Each trial used the example budgets without manual edits.

| Model | Scenario | Individual | Integration | Calls | Tokens | CLI → watched milliseconds |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Freight | 2/2 | passed | 2 | 483 | 2,054 → 2,089 |
| Qwen3-4B-Instruct-2507 | Freight conflict | 2/2 | failed | 2 | 483 | 2,036 → 2,096 |
| Qwen3-4B-Instruct-2507 | Storage | 2/2 | passed | 3 | 786 | 2,488 → 2,534 |
| Qwen3-1.7B | Freight | 0/2 | skipped | 8 | 2,634 | 2,262 → 2,281 |

Individual patch texts, combined patch availability and contents, verdicts, retries and usage matched the direct CLI. Times come from the batch reports and exclude server startup and viewer delays. WebKit checked the live graph at 1,230, 375 and 320 CSS pixels. The conflict displayed a failed parent and two successful children. Only successful pairs delivered a combined diff.
