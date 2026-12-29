# Inspect repair experience by batch

Use the existing ledger and the same project directory used for [opted-in repairs](phase-31.md). This command makes no model requests and opens the ledger read-only. A missing ledger produces an error without creating the file or directory.

~~~bash
catd --db ./trial.sqlite experience --repo ./fixture --by-batch
~~~

The usual summary gains a **by_batch** list. It contains at most four entries, newest completion first. Each entry uses the summary format with one parent ID in **batches**. The ID matches run_id in the original repair batch report. Only delivered, opted-in batches contribute. A project with no recorded batches has an empty list.

## Reading the numbers

- Compare **succeeded**, **failed** and **retries** with the size of each batch. A task that passes on its fourth call counts as one success, three retries and one recovery.
- **failed_without_call** distinguishes a failure before dispatch from a call with missing usage. Check **unreported_calls** and **invalid_calls** before interpreting token totals. Input already includes cached tokens. Known cost excludes unpriced calls.
- Add [--retry-limits](phase-32.md) for a replay across the whole window. It appears only at the top level. The batch rows and replay come from the same read transaction. The --clear option must be used separately.

Inspection adds no stored history. It reports no task names, model aliases, paths, prompts, source, patches or diagnostics. The counts cannot establish why a batch performed differently. Tasks, revisions and models can differ. Nothing in this report changes permissions, prompts or retry budgets.

## Offline observations

Two offline models each ran four two-task batches in a disposable synthetic checkout. Each task had four attempts, 1,024 completion tokens, 45 seconds and an independent verification suite. The aggregate results, retries and usage reproduced the earlier controls without manual corrections.

| Model | Verified | Retries | Calls | Reported tokens | Batch time |
| --- | ---: | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | 7/8 | 5 | 13 | 4,187 | 11.28 s |
| Qwen3-1.7B | 0/8 | 24 | 32 | 11,776 | 9.77 s |

The larger model's four batches used 575, 928, 932 and 1,752 tokens in report order. Three of its five retries came from the oldest batch. On a separate four-task project the models verified three tasks and one task respectively. Every batch matched its recorded usage across process restarts. Clearing removed the references and preserved ledger totals.

[Compare the batch results offline](phase-70.md) in the Repair experience view.
