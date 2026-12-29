# Compare recent repair batches offline

Open [Repair experience](../ui/experience.html) directly or choose **Repair experience** in the [Run explorer](../ui/index.html). Keep the adjacent scripts and stylesheets together. The page starts empty and needs no server or model.

Use a ledger with [recorded synthetic batches](phase-31.md). Export one project's [batch summary](phase-69.md) to a new file outside the checkout, then choose **Open report** and select that file.

~~~bash
catd --db ./trial.sqlite experience --repo ./fixture --by-batch > experience.json
~~~

## Read the comparison

- The top cards summarize up to four batches. The rows below break down those same totals, newest completion first. The batch ID is the parent run ID, which can differ from completion order.
- Each mark represents one task, grouped by first-try verification, recovery on retry or failure. Expand a row for exact counts. Use Tab to focus a row and Enter or Space to toggle it.
- The longest bar represents the largest reported token count in the window. Input already includes cached tokens. Missing usage means a bar can understate actual consumption. Invalid reports are part of missing usage. Known cost excludes unpriced calls and is shown in millionths of a US dollar.
- An optional --retry-limits section is checked on import. The chart shows observed batches only. Use the [CLI replay](phase-32.md) to inspect alternative limits.

Choose **Clear** to discard the current view. Opening another file replaces the view, including when validation fails. Neither action changes the ledger or deletes files. The page accepts one UTF-8 JSON export up to 64 KiB. It checks safe integer counters, batch IDs, order and reconciliation with the totals. A consistent file can still be fabricated. The viewer cannot determine whether tasks are comparable or authorize a new run.

## Offline checks

WebKit loaded 15 synthetic reports over a temporary loopback server and the same reports plus two independent exports directly from disk at widths of 1,230, 768, 375 and 320 pixels. Checks included an empty window, missing usage, focus, expansion, clearing and invalid input. No report content was requested by a server.

The two additional exports came from four new sandboxed tasks per model. Qwen3-4B-Instruct-2507 verified three in eight calls with 2,572 tokens. Qwen3-1.7B verified none in 16 calls with 5,301 tokens. The reports reconciled with the ledger after restarts. Viewing added no calls, retries, corrections or token use.
