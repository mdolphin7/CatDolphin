# Phase 46 · Verify repairs across two files

Use two standalone Python modules in a trusted synthetic project with the existing [sandbox](repair.md). Review the pinned source files, both visible tests, both independent tests and one additional integration suite that imports the two modules together. Keep the plan outside the checkout.

Optionally [check integration inputs before model calls](phase-74.md) with `--preflight-integration`.

## Authorize one pair

Add an `integration` object to the [external plan](phase-20.md). Replace the root and commit placeholders before use.

~~~json
{
  "root": "/absolute/path/to/fixture",
  "base": "FULL_COMMIT_ID",
  "tasks": [
    {"name":"packing", "symbol":"box_fee", "goal":"Charge four per box", "file":"packing.py", "test":"tests/test_box_fee.py", "holdout":"checks/boxes.py"},
    {"name":"shipping", "symbol":"label_fee", "goal":"Charge three per label", "file":"shipping.py", "test":"tests/test_label_fee.py", "holdout":"checks/labels.py"}
  ],
  "integration": {"tasks":["packing", "shipping"], "test":"checks/combined.py"}
}
~~~

~~~bash
catd --json repair packing --also shipping --plan-stdin --verify-pair \
  --repo /absolute/path/to/fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 < reviewed.json
~~~

Both names must match the explicit selection in either order. Use distinct importable paths for the two modules and five suites. The integration test cannot overlap another input or dependency. For shared dependencies and private workflow modules, [authorize the integration dependencies](phase-47.md). Private callers stay in their own individual suites. For two functions in one module, omit the integration object and use [same-file verification](phase-43.md).

## What gets tested

Each repair passes the usual function, expression, test identity and usage checks separately. In this example the host then stages just the two original modules and the approved integration test at the pinned commit. The sandbox must load both modules and run a nonempty suite without errors. Baseline assertion failures are allowed.

The host replays both patches in a fresh directory and compares both sources byte for byte with the independently verified versions. It checks that the integration test is unchanged. The sandbox runs the same test identities on the combined sources. No integration output is sent to the model. This mode tests the combination through the additional suite only. The four individual suites keep their original isolation.

Inspect the exit status and [integration result](phase-43.md). Only a passing pair with a successful final HEAD check can deliver a [combined patch](phase-44.md). Failed integration can leave two independently successful child receipts. No checkout changes are made.

## Offline comparison

Four synthetic projects per model used the budgets above, two files and 100 unrelated modules each. The shipping and packing case and a second storage and network case each had a compatible and a contradictory total. Each ordinary batch and corresponding authorized run used two calls, zero retries and no manual corrections.

| Model | Project | Tokens per batch | Compatible seconds individual → pair | Contradictory seconds individual → pair |
| --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Shipping | 449 | 1.77 → 1.88 | 1.63 → 1.84 |
| Qwen3-1.7B | Shipping | 456 | 1.35 → 1.56 | 1.45 → 1.65 |
| Qwen3-4B-Instruct-2507 | Storage | 465 | 1.63 → 1.82 | 1.65 → 1.86 |
| Qwen3-1.7B | Storage | 472 | 1.35 → 1.56 | 1.40 → 1.55 |

All 16 individual repairs passed. The eight authorized batches delivered four compatible patches and withheld four contradictory combinations. Individual patch texts and usage matched the baseline. Each delivered diff passed Git's application check. Timings exclude model startup.
