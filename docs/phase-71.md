# Replay attempt limits offline

Export a synthetic project's [recorded repair history](phase-69.md) with retry replay included. Choose a new output file outside the checkout.

~~~bash
catd --db ./trial.sqlite experience --repo ./fixture --by-batch --retry-limits > replay.json
~~~

Open [Repair experience](../ui/experience.html), select **Open report** and choose the export. Under **Retry replay**, select a limit or focus the selected radio button and use the arrow keys. The choices run from one call per task through the highest attempt observed, up to four. The first call counts as an attempt. The highest observed limit starts selected.

## Reading a replay

The cards and batch rows above the panel always show the original observations. The panel asks what would have remained if each task had stopped at the selected limit and earlier calls had stayed identical.

- **Verified tasks retained** counts tasks already verified by that attempt. **Verified tasks lost** counts tasks verified later.
- **Calls skipped** includes all later attempts, including those with missing usage.
- **Reported tokens skipped** counts measured input and output from later calls. Cached input counts once. A warning indicates missing usage in the skipped calls. Invalid counts are part of the missing total. The actual token total is then unknown.

The replay covers the whole selected window. It makes no model calls, changes no settings and cannot predict future savings. A report without --retry-limits shows the original batch view. A nonempty window with no calls has no attempt choices. Clearing or replacing the file discards the selection.

## Offline checks

Two models ran four new synthetic tasks with four attempts, 1,024 output tokens and 45 seconds per task. Each replay was reconciled with the independent verification results and ordered usage events. No manual corrections were made.

| Model | Verified | Calls | Reported tokens | Seconds | Verified tasks lost at one attempt | Reported tokens skipped |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | 3/4 | 9 | 2,891 | 6.16 | 2 | 1,855 |
| Qwen3-1.7B | 1/4 | 13 | 4,167 | 3.94 | 0 | 3,132 |

A separate scripted task verified only on its fourth attempt. A three-attempt cap would have lost that success. Another report included four skipped calls at a one-attempt limit, with 30 reported tokens and one missing usage record. Neither example justifies applying a new limit automatically.
