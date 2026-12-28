# Phase 54 · Try a watched repair in a disposable project

After [building the release CLI](../README.md#set-up-the-cli), run this from a trusted checkout on macOS or Linux. Use Python 3.9 or newer, Git, a working [repair sandbox](repair.md) and an existing trusted offline chat model with JSON mode. Replace the model alias and port with the values for your server.

~~~bash
python3 -EsB ui/workbench/run_batch.py --trial --model candidate --port 18153
~~~

Open the temporary loopback URL printed on stderr. The graph shows two repairs, their reported tokens and the [final batch result](phase-53.md). Work starts after five seconds even if no browser connects. The page remains available for 30 seconds after completion. Adjust these intervals with --delay (0–10) and --linger (0–180). Ctrl+C requests cancellation during execution and closes the page during the final display interval.

## What the command authorizes

Running --trial authorizes the fixed [fixture](../evals/watch_trial.py) and [synthetic tasks](../evals/retry.py) only. It creates a temporary Git project and supplies its own pinned plan to the CLI. No project or plan is needed from you. The trial ignores terminal stdin and rejects project, task, pair and budget overrides. It does not download or start a model. Use only a server you trust to keep requests local.

- The first function should count started billing intervals of 11 minutes. The second should advance a slot by three and wrap at eight.
- Both functions import the same fixed policy. Each has a visible test and a private downstream suite. A fifth suite checks their combined result through a separate caller.
- Each repair gets up to four attempts, 1,024 completion tokens and 45 seconds. Joint verification uses the remaining time. The browser cannot submit work, inspect the plan or retrieve a patch.

## Read the result

The terminal receives a JSON report on stdout. Check the exit status and integration field. Only a passing pair delivers a combined patch. If either repair fails, integration is skipped. An interruption can leave no report. The temporary checkout and ledger are cleaned up when the wrapper exits. No changes are applied to your project. For your own reviewed synthetic fixture, use the [plan-based command](phase-52.md).

## Verification

WebKit showed one parent and two children at 1,230 and 320 CSS pixels. The trial matched the previous manually prepared fixture's individual patches, outcomes, retries and usage. There were no manual corrections. Times exclude model startup and display delays.

| Model | Verified | Integration | Calls | Tokens | Manual plan → trial milliseconds |
| --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 2/2 | passed | 2 | 572 | 2,166 → 2,157 |
| Qwen3-1.7B | 0/2 | skipped | 8 | 2,926 | 2,503 → 2,503 |

The separate conflict control verified both individual edits on the larger model but withheld the combined patch. Additional local checks covered invalid overrides, unrelated working directories, missing usage, interruption, service shutdown and removal of the temporary files.
