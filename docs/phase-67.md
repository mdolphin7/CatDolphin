# Review configuration regressions across two commits

A shorter replay delay can fix a retention problem while an increased worker count exceeds the pool size. The violation count stays the same. Use --since with [check-constants](phase-66.md) to see what changed for each rule.

Use a trusted synthetic Git checkout and replace both placeholders with distinct full lowercase commit IDs. The second ID must be the current HEAD.

~~~bash
catd check-constants --repo ./fixture --since FULL_BASE_ID --lookup-head FULL_HEAD_ID \
  --rule replayDays:lt:KEEP_DAYS \
  --rule workerCount:le:POOL_SIZE \
  --rule chunkBytes:le:MAX_REQUEST_BYTES \
  --rule apiVersion:eq:API_VERSION
~~~

## Reading the comparison

The JSON report identifies both snapshots in **base** and **head**. The **before** and **after** maps contain only selected settings, each with its value, path and source line when known. **changed** lists names whose known integer values differ. A move to another line or file alone does not count as a value change.

The **results** list follows terminal rule order. Each entry includes the status at both commits and a transition. **counts** totals each transition.

| Transition | Baseline | HEAD |
| --- | --- | --- |
| introduced | satisfied | violated |
| resolved | violated | satisfied |
| persistent | violated | violated |
| stable | satisfied | satisfied |
| unknown | Either snapshot lacks evidence | Check both setting maps |

The command exits successfully only when all transitions are stable or resolved. A missing baseline value makes the transition unknown even when HEAD passes. A violation or unknown prints a report with **passed** false and exits nonzero. Invalid revisions, a detected HEAD change or a fatal lookup error stop the comparison without a report.

Both commits share a ten-second deadline and 64 KiB Git output budget. The command checks the specified snapshots directly. It does not require ancestry, choose a merge base, read a previous report, execute code, open a ledger or contact a model. Omit --since to retain the single-commit format. Keep reports private.

## Offline checks

Two four-rule scenarios in both Git object formats matched independent single-commit checks. Removing a protocol setting changed a persistent violation to unknown. Four additional synthetic cases covered a new violation, a fix, unchanged compliance and persistent failure.

In a separate comparison, six deterministic checks took 0.67 seconds in one run. Five had changed assignments suitable for model questions. Each question included the unchanged threshold explicitly. Qwen3-4B-Instruct-2507 used 10 calls and 2,182 tokens in 3.07 seconds. It classified three changes correctly, misclassified a persistent violation and lacked citations once. Qwen3-1.7B used 10 calls and 2,201 tokens in 1.86 seconds. All five replies lacked the required citations. No manual corrections were made. The deterministic result checks only the selected numeric relations.

To see temporary violations and evidence gaps between endpoints, [add reviewed checkpoints](phase-68.md).
