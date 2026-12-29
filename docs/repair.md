# Repair one Python return expression

Use only a trusted checkout, trusted tests and a trusted loopback chat completions server supporting JSON output. Check both files for private data first. The model receives both files in full, the goal and a short diagnostic. Local servers can forward requests elsewhere.

```bash
catd repair 'Fix the failing test.' --repo . --model qwen-eval --port 18149 > fix.patch
git apply --check fix.patch
```

The default selects exactly one Python file each under src/ and tests/, ignoring __init__.py. For larger projects pass both `--file src/sample/simple.py --test tests/test_simple.py`. The files must work alone with the standard library and use module names distinct from preloaded Python modules. Both must be committed, regular non-executable UTF-8 files with LF line endings, at most 16 KiB each. The source must end with LF and contain at most 300 lines. Automatic discovery limits the path listing to 16 KiB.

## Verification

1. Pin HEAD and copy only the two blobs to a temporary directory. Ignore local edits. Run the original tests and require a failing assertion.
2. Request one changed return statement. The host constructs a unified diff, applies it to a fresh copy and compares the result with the expected bytes. A Python syntax tree check limits the change to one expression with arithmetic, comparisons, conditionals, names and numeric or boolean constants. On reviewed batch retries the host can [restore an omitted return keyword](phase-79.md) for a conditional expression.
3. Rerun the same test IDs. Reject skipped tests, errors, missing imports and empty suites. Give feedback on invalid edits, failed assertions, candidate discovery errors and candidate test exceptions. A baseline with test errors stops before model inference. Stop on runner errors. Check HEAD again before accepting a result.
4. Publish the verified patch or JSON receipt to stdout with a three-second write budget. A failed write fails the run and preserves recorded model usage. Discard partial output on failure.
5. Review the patch against that commit before applying. The checkout can change after verification. Passing selected tests cannot establish general correctness. The command never applies the patch to the checkout.

Use `--json` for the run ID, commit, paths, attempts, test counts and patch. Check usage with `catd events --json` using the same ledger. Keep the ledger and redirected output separate from project files. Defaults are two attempts and 90 seconds. Set `--attempts` from 1 to 4 and `--timeout-secs` from 1 to 600. Each completion requests at most 512 output tokens. Use `--max-output-tokens 600` to share 600 output tokens across all attempts. By default each attempt has room for 512. A missing completion count consumes the full requested allowance. Each test run has ten seconds of wall time and five CPU seconds.

The runner uses macOS sandbox-exec with Command Line Tools Python or Linux /usr/bin/bwrap with namespaces and /usr/bin/python3 as a non-root user. Linux requires an enforced zero child-process limit. It refuses to run without a supported sandbox. Windows repair is unsupported. Git configuration, dependencies, operator overloads and tests must be trusted. Resource isolation is limited, particularly memory on macOS.

## Local acceptance exercise

In a disposable clone of [PyPA sampleproject](https://github.com/pypa/sampleproject/tree/621e4974ca25ce531773def586ba3ed8e736b3fc), change the plus sign in src/sample/simple.py to a minus and commit locally. Keep the upstream test unchanged. Run the command above with Qwen2.5-1.5B-Instruct Q4_K_M served by llama.cpp b13678 at temperature zero. The macOS release build reproduced the failure, selected both files automatically and restored the original bytes in one call (203 input tokens including 49 cached, 14 output). The patch passed the original test in a separate clone and additional inputs of -100, -1, 0, 1, 100 and 10^20. This is one seeded regression. CI needs no live model.

See the [offline repair benchmark](phase-16.md) for the development and transfer suites.

Optional independent validation is available with [repair --holdout](phase-18.md). Only the source and visible test are included in model prompts.

To reject a changed commit between lookup and repair, use [the optional --expect-head check](phase-18b.md).

For multiple reviewed tasks in one trusted synthetic checkout, see [repair plans](phase-20.md).

[Repeated patches](phase-21.md) spend a model attempt but skip duplicate sandbox work within the same run.

For a single reviewed task with an exact subtraction contract, see [local verification without a model](phase-83.md).
