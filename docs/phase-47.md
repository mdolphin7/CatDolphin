# Phase 47 · Check a workflow across two repaired modules

A packing module calculates how many boxes an order needs. A freight module calculates the price for that box count. Both import the same policy. An independent caller feeds the first result into the second function so a single suite can check the final quote.

## Authorize the dependencies

Review the files at the pinned commit of a trusted synthetic project. In the [cross-file plan](phase-46.md), set `shared_modules` to `["policy.py"]` on each task. Authorize the policy again in the integration object and list the private caller there only.

~~~json
{
  "integration": {
    "tasks": ["boxes", "charge"],
    "test": "checks/combined.py",
    "shared_modules": ["policy.py"],
    "private_modules": ["workflow.py"]
  }
}
~~~

~~~bash
catd --json repair boxes --also charge --plan-stdin --verify-pair \
  --repo /absolute/path/to/fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 < reviewed.json
~~~

Both integration lists default to empty. The shared paths must match both tasks exactly in any order. The host compares the pinned bytes before replay. The integration lists permit four dependencies in total, in addition to the two edited modules and the integration test. Each path must name a reviewed regular Python file. Private integration paths cannot overlap task inputs, task dependencies or the integration test, including recognized import aliases.

Individual suites never receive the private workflow. The integration sandbox receives both sources, their shared modules, the integration test and its private modules. Every declared module must load on both the original and patched runs. Replay must preserve the test and all dependencies byte for byte. As before, only a passing combination with a successful final HEAD check delivers a [combined patch](phase-44.md). A skipped check means individual verification was incomplete.

## Offline comparison

The first project combined ceiling division with tiered freight charges. A separate project calculated storage usage after a free allowance and capped the resulting charge. Each project had 100 unrelated modules. The incompatible variants changed one expected total by one unit. Each task had four attempts, 1,024 completion tokens and 45 seconds. No answers were corrected manually.

| Model | Workflow | Individual successes per batch | Compatible / incompatible | Calls / retries | Tokens | Seconds before → after, compatible / incompatible |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Freight | 2/2 | passed / failed | 2 / 0 | 483 | 2.05 → 2.07 / 1.80 → 2.07 |
| Qwen3-4B-Instruct-2507 | Storage | 2/2 | passed / failed | 3 / 1 | 786 | 2.21 → 2.51 / 2.23 → 2.55 |
| Qwen3-1.7B | Freight | 0/2 | skipped / skipped | 8 / 6 | 2,634 | 2.27 → 2.21 / 2.23 → 2.24 |
| Qwen3-1.7B | Storage | 1/2 | skipped / skipped | 7 / 5 | 2,153 | 2.18 → 2.17 / 2.11 → 2.16 |

The ordinary batches and authorized runs produced identical individual proposals, calls, retries and usage. Token counts are per batch. Times exclude model startup. The two delivered diffs passed Git's application check. The smaller model repeated failed edits and never reached integration. These runs do not establish a general success rate.
