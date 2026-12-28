# Phase 43 · Verify two repairs together

Two individually passing edits can break each other's tests even when [their diffs do not overlap](phase-42.md). To authorize a combined check, review both tasks, their code and all four suites in a trusted synthetic [plan](phase-20.md). Select the two names explicitly and add `--verify-pair`.

~~~bash
catd --json repair boxes --also cartons --plan-stdin --verify-pair \
  --repo /absolute/path/to/fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 < reviewed.json
~~~

For this mode both tasks target different functions in the same file at the reviewed commit. For separate modules, [authorize a cross-file integration suite](phase-46.md). Both tasks can use [the same shared dependencies and separate downstream checks](phase-45.md). Experience recording is unsupported in this mode. Ordinary batches still check each proposal separately.

## Reading the result

Check the exit status and the top-level `integration` field. The [offline viewer](../ui/index.html) shows the reported result in the batch receipt. Child states, patches and counts continue to describe the individual checks. The parent fails if the requested pair does not pass, even when both children succeeded.

| Result | Meaning |
| --- | --- |
| passed | Both visible suites and both independent suites passed on identical combined source bytes. |
| failed | A suite failed an assertion on the combination. |
| error | Replay or verification could not be trusted, including changed test identities. |
| timeout | The remaining batch time expired. |
| skipped | At least one individual repair did not finish successfully. |

The host retains the verified snapshots only in memory. It rebuilds each edit against the other individually tested version and requires identical final bytes in both orders. Each suite gets its own temporary directory with patch replay, source comparison, the existing sandbox and return-expression validation. The test count and identities must match that suite's original baseline. Verification stops on the first failure and sends no feedback to the model. It uses the remaining time within twice the per-task allowance. The final HEAD check remains separate. A stale commit or interruption during integration withholds the report.

The checkout is untouched. A passing result includes a [combined patch](phase-44.md) alongside both original proposals. Passing the selected tests does not establish project-wide compatibility.

## Offline verification

Each synthetic project had 100 distractor files. Two separate functions changed without overlapping hunks. In the negative cases, one independent test depended on the other function's old behavior. The second set changed the functions, order and line positions. Each task used the example limits. No manual changes or retries were needed.

| Model | Set | Tokens per batch | Compatible seconds before → after | Incompatible seconds before → after |
| --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | First | 521 | 1.73 → 2.21 | 1.68 → 1.92 |
| Qwen3-1.7B | First | 531 | 1.46 → 1.82 | 1.41 → 1.57 |
| Qwen3-4B-Instruct-2507 | Second | 548 | 1.69 → 2.17 | 1.74 → 1.88 |
| Qwen3-1.7B | Second | 556 | 1.41 → 1.81 | 1.42 → 1.62 |

All eight batches passed individually and their diffs passed Git's application check. Combined verification accepted the four compatible pairs and rejected the four contradictory pairs. Each batch retained both original patch texts, two calls and unchanged usage. The extra time covers local replay and tests. These single trials exclude model startup.
