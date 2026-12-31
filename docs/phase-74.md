# Check integration inputs before spending model tokens

For a [reviewed cross-file pair](phase-46.md), add `--preflight-integration`
to the terminal command. A successful check continues directly into repair.

~~~bash
catd --json repair packing --also shipping --plan-stdin --verify-pair \
  --preflight-integration --repo /absolute/path/to/fixture \
  --model candidate --port 18153 --attempts 4 --max-output-tokens 1024 \
  --timeout-secs 45 < reviewed.json
~~~

Before starting either child, CatDolphin checks the integration test and its
shared and private modules at the exact reviewed HEAD. It also checks both
individual holdout suites, their private dependencies, both source files and
both visible tests. Source files must end in LF and have at most 300 lines.
Each input must be a regular
non-executable text blob within 16 KiB. Working copies cannot satisfy the check.
Both selected symbols must also have a unique [source and test link](phase-17b.md)
matching the reviewed paths. A missing, ambiguous or mismatched link stops the
pair before either task starts. Each child still checks the pinned commit.
The check uses the first task's time budget and executes no Python. If an input
is unavailable, the parent fails with a generic error on stderr, no JSON report
and zero model calls. Without the flag the existing behavior is unchanged.

These checks do not establish correctness. Individual tests and downstream integration still
run under the original sandbox and verification rules. Only a passing pair with
successful patch replay can deliver a combined patch.

## Offline comparison

The same synthetic pair ran with and without the option. Removing either the
integration suite or a private dependency from the plan's available inputs
reduced each invalid run from 2 calls and 572 tokens on Qwen3 4B Instruct 2507
or 8 calls and 2,926 tokens on Qwen3 1.7B to zero calls in 0.06–0.13 seconds.
No manual corrections were made. On the valid pair, usage stayed unchanged.
The larger model passed integration (2.33 → 2.59 seconds). The smaller model
failed both individual repairs (2.64 → 2.76 seconds). Timings exclude model startup.
