# Phase 49 · Inspect recoveries in one batch

Open the [Run explorer](../ui/index.html), select **Open local report** and choose one synthetic [repair batch JSON](phase-34.md). Scroll below the graph to **Repair outcomes**. Click a task in the graph to check its original attempt sequence. The viewer requires no server or model.

## Read the counts

The summary separates tasks verified on their first attempt from tasks verified later. A repeated proposal is an attempt whose patch the host recognized as a previous failure. A task with two repeats followed by verification counts as two repeated proposals, one recovery and one recovery after a repeat.

Each remaining card groups tasks by their first unsuccessful attempt. A task that stopped before an attempt goes into a separate group. A card shows how many recovered and how many stopped at the attempt limit, at the output limit, by cancellation or for another reason. The limit counts include only tasks that failed when their budget ran out. A task verified on its final retry counts as a recovery. Skipped tasks never started. They appear only in the batch totals. Individual recovery does not establish that a pair passed integration.

Token counts cover all attempts of the tasks in that group. They include cached input once. Missing usage stays visible. A missing report cannot establish zero cost or the cost of a specific retry.

## Scope

Only the selected batch contributes. Selecting another valid report replaces the previous summary. Invalid imports leave the prior view and show an error. History, examples and live observation do not show this summary. The ledger lacks the per-attempt outcome labels needed to reconstruct it. The viewer neither pools projects nor stores a profile. Counts describe the report and cannot authenticate it, choose a future retry limit or authorize execution.

## Checks

Two offline models ran the same four new synthetic tasks with a four-attempt limit, 1,024 completion tokens and 45 seconds per task. Each task included an independent downstream check. No manual corrections were made.

| Model | Verified first try | Recovered | Repeated proposals | Attempt limit | Calls | Tokens | Seconds |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | 2 | 1 | 3 | 1 | 8 | 2,329 | 5.00 |
| Qwen3-1.7B | 0 | 0 | 3 | 4 | 16 | 5,130 | 3.88 |

Both models repeated one proposal three times after an independent failure. The larger model also recovered from a rejected edit on another task. A separate scripted case verified on the fourth attempt after two repeats. These observations do not justify cutting the retry budget.

An independent calculation agreed with the viewer on 71 individually loaded reports. WebKit checks at 1,230, 375 and 320 CSS pixels covered replacement, errors, history, privacy and layout. Analysis added no model calls. The earlier conditional-expression reminder increased usage without increasing verified repairs and remains disabled.

See [consecutive unchanged edits](phase-78.md) to identify tasks that spent multiple calls without changing a line.
