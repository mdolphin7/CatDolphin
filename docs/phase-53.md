# Phase 53 · Track repair progress and the final batch result

Start a [reviewed batch](phase-36.md) or [verified pair](phase-52.md) from the terminal. Open its temporary loopback URL. The progress bar shows finished repairs out of the number selected in the terminal. The counts below the bar separate passed, failed, cancelled and unstarted repairs.

A finished repair has passed or failed its own checks. A cancelled repair is counted separately. A full bar can appear while the parent is still running. **Awaiting final batch result** means every selected repair has finished and the parent has yet to report a final outcome. Between repairs the graph can briefly show zero active children. The bar keeps the original total throughout.

Check the parent status and terminal output before using a result. For example, two successful children can be followed by a failed batch if the combined tests fail or the reviewed commit changes. The live viewer cannot distinguish these causes. The parent may also be cancelled after both children finish.

Only the terminal wrapper supplies the planned count, an integer from two to eight, in the local page. Task names, plans, files, model settings and patches stay out of the browser. Piped watchers and offline imports do not display this bar. If updates stop or the connection expires, the bar disappears and the remaining counts describe the last snapshot.

## Checks

A delayed synthetic integration suite kept the parent running for about three seconds after both repairs succeeded. WebKit observed the waiting state before success, conflicting checks, a changed commit and cancellation. Each terminal state replaced the waiting message. Tests also covered gaps between tasks, excess children, early termination, invalid counts, stale snapshots and connection loss.

The [four watched trials](phase-52.md) used the same model settings, reviewed fixtures and budgets as before. Each retained the same individual patches, verification outcomes, calls, retries and token counts without manual correction. Times exclude model startup and display delays.

| Scenario | Model | Repairs passed | Batch | Tokens | Milliseconds before → after |
| --- | --- | --- | --- | --- | --- |
| Freight | 4B | 2/2 | succeeded | 483 | 2,089 → 2,065 |
| Freight conflict | 4B | 2/2 | failed | 483 | 2,096 → 2,127 |
| Storage | 4B | 2/2 | succeeded | 786 | 2,534 → 2,518 |
| Freight | 1.7B | 0/2 | failed | 2,634 | 2,281 → 2,325 |

The page was checked at 1,230, 375 and 320 CSS pixels. Polling can miss short intermediate states. These timings do not establish a speed change.
