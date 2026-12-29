# Inspect configuration rules at selected checkpoints

A comparison of two commits can miss a temporary failure. To inspect intermediate settings, add one or two --checkpoint options to a [two-commit rule check](phase-67.md). Use a trusted synthetic checkout and distinct full lowercase commit IDs. The last ID must match HEAD.

~~~bash
catd check-constants --repo ./fixture --since FULL_BASE_ID \
  --checkpoint FIRST_REVIEWED_ID --checkpoint SECOND_REVIEWED_ID \
  --lookup-head FULL_HEAD_ID --rule replayDays:lt:KEEP_DAYS \
  --rule workers:le:SLOTS --rule protocol:eq:VERSION
~~~

The host checks the baseline, the checkpoints in the order supplied and finally HEAD. It never selects intermediate revisions or infers ancestry. Each entry in **samples** identifies the commit and the requested settings with their values and source locations. Keep this report private.

## Read the timeline

For each rule in **results**, the **statuses** list follows the samples. Each entry in **transitions** compares the corresponding sample with the next one. A rule that goes from satisfied to violated and back to satisfied shows introduced followed by resolved. A missing value makes both adjacent transitions unknown. Do not infer when a problem first occurred or what caused it from these samples.

- **head_passed** means every rule is satisfied in the reviewed HEAD.
- **passed** requires every rule to be satisfied at every selected sample. Only this result exits successfully. A violation or unknown at any sample produces a report and nonzero exit, even after a recovery.
- Omitting checkpoints preserves the original one- and two-commit reports and exit behavior. In particular, a two-commit comparison can pass after a confirmed fix.

All three or four snapshots share the existing ten-second deadline and 64 KiB Git output limit. Only explicitly selected names from supported [constant modules](phase-65.md) are reported. Invalid or repeated revisions, detected HEAD drift, interruption or fatal retrieval errors stop publication. Checking uses no model or ledger and runs no project code.

## Offline observations

A four-rule example appeared to have two stable passes and two persistent violations when only its endpoints were checked. Intermediate samples exposed a temporary retention violation, a recovery followed by a recurrence in worker count and a protocol evidence gap. Only the payload rule was violated at every sample. Three- and four-sample reports matched individual checks in both Git object formats, including reordered checkpoints.

Three additional synthetic histories produced the nine expected transitions in 0.63 seconds in one run. Separate local model questions about each adjacent diff included the numerical threshold explicitly. Qwen3-4B-Instruct-2507 used 18 calls and 3,810 tokens in 5.56 seconds. It described three consecutive compliant changes as recoveries. Qwen3-1.7B used 18 calls and 3,850 tokens in 2.99 seconds and produced no publishable answers. No manual corrections were made. These measurements concern the selected numeric rules only.
