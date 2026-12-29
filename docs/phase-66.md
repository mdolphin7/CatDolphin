# Check several configuration rules at one commit

Suppose a worker may be asked to replay events older than the service retains. Check that delay alongside concurrency, payload and protocol constraints in one read-only command. Use a trusted synthetic Git checkout and replace FULL_COMMIT_ID with the full commit you reviewed.

~~~bash
catd check-constants --repo ./fixture --lookup-head FULL_COMMIT_ID \
  --rule replayDays:lt:KEEP_DAYS \
  --rule workerCount:le:POOL_SIZE \
  --rule chunkBytes:le:MAX_REQUEST_BYTES \
  --rule apiVersion:eq:API_VERSION
~~~

Each rule compares its left operand with its right operand. Use lt for strictly less, le for less than or equal and eq for equal. Select one to eight distinct rules. Reusing a setting is fine. A rule comparing a name with itself, a duplicate rule or a reversed duplicate equality is rejected. Use names that match the same units and meaning. CatDolphin checks literal numbers only.

## Read the result

The JSON report lists the commit in **base** and preserves rule order in **results**. **settings** contains only requested names. A known setting includes its committed path, one-based source line and integer value. Keep this information private. For example, a replay delay of 20 and a retention limit of 14 violate the first rule even when the other three pass.

| Status | Meaning |
| --- | --- |
| satisfied | Both values are known and the relation holds. |
| violated | Both values are known and the relation fails. |
| unknown | At least one operand lacks usable evidence. Its setting is null. |

The top-level counts summarize these statuses. Only **passed** equal to true yields exit code zero. A violation or unknown produces a report and a nonzero exit. Invalid arguments, detected revision drift, timeout or a fatal retrieval error stop the check without a report. Check both the exit status and the report before acting.

## Scope

Use the [constant module format](phase-65.md). Each name must have one whole-identifier hit in eligible tracked source. Missing and ambiguous hits are unknown. An unsupported expression anywhere in a selected module makes every selected binding there unknown, even if other modules are valid. A file over 1,024 bytes can abort the check. A single Git search and the subsequent reads share a 64 KiB output budget and a ten-second deadline. Each selected module is loaded at most once.

The command checks HEAD before retrieval and again before returning results. All reads use the initial commit. These checks do not lock Git. The command never executes repository code, loads a plan from the checkout, calls a model or opens the run ledger. A successful report grants no permissions.

## Offline checks

Two synthetic four-module projects exercised eight rules. Both results matched four separate paired lookups per project, including strict and inclusive bounds at equality. The first report contained two violations and two satisfied rules. After an unsupported expression was introduced, two rules became unknown and the remaining two stayed measurable.

In one run the two aggregate checks took 0.19 seconds and emitted 1,810 bytes combined. The eight separate previews took 0.55 seconds and emitted 6,292 bytes including unrelated settings. Independent model questions on the same commits used 16 calls per model. Qwen3-4B-Instruct-2507 returned the eight correct yes/no answers but omitted the requested values from its prose. Qwen3-1.7B produced five citation failures and three invalid actions. No manual corrections were made. These small trials measure only the supported synthetic cases.

Use [--since to compare rule outcomes](phase-67.md) against a second reviewed commit.
