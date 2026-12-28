# Phase 11 · Visual control center

## Acceptance criteria

- Display explicitly selected local dashboard snapshots as a task graph with parent links, activity counts, token accounting and project reviews. Never send or persist imported data.
- Navigate independent frames without accumulating usage. Show missing, invalid and unpriced calls separately. Keep cached input within the input count.
- Check keyboard operation, narrow layouts, empty and large trees, untrusted labels, malformed data and input limits. Require no service or external assets.

## Try the viewer

Open [ui/index.html](../ui/index.html) from the local checkout in a modern browser. Keep the adjacent scripts and stylesheet together. The built-in example uses synthetic data. Select a run to inspect its usage. Use the arrow buttons or focus the slider and use the keyboard to replay snapshots.

The active task count includes only running roots. The active subtask count includes running descendants at every depth. In the example, Weekly Report, Search Coding and IcM Triage are three tasks with four active subtasks. Their reported totals are 1,600, 2,400 and 800 tokens. Each node includes its own usage and all descendants, including completed work. Select a parent to see direct usage separately. Adding parent and child totals would double count work. Cached input is already included in the 4,800 reported tokens.

To try your own synthetic export, follow the [CLI setup](../README.md#set-up-the-cli) and run this in a POSIX shell from the repository root.

~~~bash
(
  set -eu
  demo=$(mktemp -d "$PWD/target/view-demo.XXXXXXXX")
  export CATD_DB="$demo/ledger"
  catd start 'Example report'
  catd start 'Check totals' --parent 1
  catd dashboard --project "$demo" --json > "$demo/history.jsonl"
  catd record 2 --model fixture --call-id sample --input 1200 --cached 400 --output 80
  catd finish 2 succeeded
  catd dashboard --project "$demo" --json >> "$demo/history.jsonl"
  printf '%s\n' "$demo/history.jsonl"
)
~~~

Select **Open local report** and choose the printed path. The last frame should show one active task, no active subtasks, 1,280 reported tokens and 400 cached input tokens. The first frame has one active task, one active subtask and unknown usage. Each snapshot replaces the previous totals. The viewer does not follow later file changes. Reopen an export to refresh it.

Keep exports private. They include run labels from the entire ledger and review IDs from the selected project. Use one ledger and project per export. The viewer checks structure and totals, but cannot verify provenance. It accepts UTF-8 JSON Lines up to 16 MiB, 60 snapshots and 500 runs per snapshot. Counts must fit JavaScript safe integers. Deep trees above 12 levels of indentation use a list with parent IDs. No task control or approval actions are available.

Run node --test ui/frames.test.cjs with Node.js 22 or later to check the parser. Viewing needs no Node.js installation.

## Acceptance

Browser acceptance was confirmed for e3eff6e. The merged version at ad6fa41 passed 109 Rust tests, 19 Python checks, four Node tests and the local release build on macOS with 96.75% Rust line coverage. Linux and Windows CI passed. Hosted macOS was cancelled for capacity. The viewer replays exported snapshots only.
