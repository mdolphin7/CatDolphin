# Phase 34 · Inspect a completed repair batch

## Acceptance criteria

- Let the local Run explorer open a single CLI batch report while retaining the existing dashboard timeline. Distinguish example data, imported snapshots and reported verification results.
- Show one parent with the named children, reported usage, failures, retries, elapsed time and ordered attempt outcomes. Never present skipped work as active or count parent tokens twice.
- Validate inputs before replacing the view. Exclude patch content, source paths and diagnostic text from the displayed model. Never send files or authorize actions.
- Exercise successful, partial, cancelled, missing-usage and malformed inputs in Node and a temporary local browser session, including two offline model reports.

## Try it

Open [ui/index.html](../ui/index.html) from the local checkout. The initial example is synthetic. Select **Open local report** to choose a single UTF-8 [repair batch](phase-24.md) JSON file up to 16 MiB. The same control still opens [dashboard JSONL](phase-11.md).

To generate a report, use a trusted synthetic project, reviewed external plan, supported sandbox and local model. From the checkout root, keep the output outside the synthetic project. The batch may return a nonzero exit status and still produce a useful partial report.

~~~bash
report=$(mktemp -d)/batch.json
catd --json repair rollover --also steps --repo ./fixture --plan-stdin --model candidate --port 18153 < reviewed.json > "$report"
printf '%s\n' "$report"
~~~

The root summarizes the batch. Select a child to see its elapsed time, reported usage, [ordered attempt outcomes](phase-25.md) and test counts or failure stage. A skipped task has no run and appears only in the skipped count. Missing usage means the reported token total may be incomplete. Cached input is already counted. There is no live activity or inferred agent count in this view.

Only select files you trust. The browser checks structure and totals, but cannot authenticate a report or rerun its tests. A report can contain code and paths. The viewer uses local memory, omits patches and source paths from the graph, and does not upload the file or apply changes. An invalid import leaves the previous view in place.

## Verification

Local WebKit checks at 1,230, 375 and 320 CSS pixels covered five synthetic CLI reports, task selection, a rejected import, dashboard replay and switching back to the example. The two narrow views stacked the batch nodes without horizontal scrolling. One offline run showed three successes and one failure with 3,075 reported tokens. Another showed four failures with 5,830 reported tokens. A cancelled batch had one interrupted child and one skipped task. Importing these files made no model calls.

See [repair outcomes](phase-49.md) to inspect retries and recoveries by first failure in one batch.
