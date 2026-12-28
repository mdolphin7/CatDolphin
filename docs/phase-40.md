# Phase 40 · Inspect cited source changes locally

## Acceptance criteria

- Open a selected synthetic preview alone or together with its answer, using only local files. Keep this view separate from the live watcher and never send files to a server.
- Show old and new lines by file and revision. Match every citation by index, revision, side, path, line, original text and change flag. Display omissions and distinguish matched references from the model's conclusions.
- Reject invalid, mismatched, stale or oversized imports without mixing sessions. Render untrusted text safely, preserve keyboard access and support narrow screens.
- Test actual synthetic CLI exports in a local browser alongside malformed cases and check existing dashboard, batch and live modes.

## Open a review

Open [ui/review.html](../ui/review.html) in a modern browser, or choose **Review changes** in the offline [Run explorer](../ui/index.html). No server or model is needed to view the files. The live watcher does not serve this page.

1. Generate a [change preview](phase-37.md) from a trusted synthetic project. Redirect the JSON output to a private file outside the checkout.
2. Select **Open exports** and choose that preview. Check both commits, the project paths and all excerpts before deciding whether to share them with a trusted local model.
3. Optionally run a [change question](phase-38.md) with those exact IDs and save its JSON output separately. Select the original preview and the answer together in one file selection. Order does not matter. A new selection clears the previous review.
4. Select a citation button to focus its source line. The number after # is the temporary evidence index. The other number is the original source line. Minus and plus signs indicate changed lines. A dot indicates nearby context. An ellipsis marks a gap in the displayed lines.

The viewer matches each reference against the preview, including its exact original text and line ending. It requires a changed citation on every side that has changes. Duplicate references and mismatched pairs are rejected. A partial citation count can mean entire files went uncited. The omitted count comes from the preview and does not count files outside the CLI's search scope.

Use only synthetic UTF-8 JSON files up to 64 KiB each. The viewer rejects unsafe paths, bidirectional override characters and malformed line records. Files are read in the tab without uploads or persistent storage. **Clear** removes the displayed review. The exported files still exist on disk. The viewer cannot authenticate a commit, verify a model's claims, run tests or apply changes.

For an independent check on simple assignments, choose [Compare changed literals](phase-41.md).

## Checks

WebKit loaded three preview and answer pairs from the [offline interface comparison](phase-38.md). All 12 citations matched the selected previews. Tests at 1,230, 375 and 320 CSS pixels covered two-column and stacked layouts, citation focus, preview-only mode, mismatched commits, literal rendering of HTML-like input and clearing. The temporary loopback host received only the page and static asset requests. No additional inference or manual answer correction was needed.
