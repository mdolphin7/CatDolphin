# Phase 18B · Bind repairs to a reviewed commit

- The user can supply the full commit ID returned by locate. Reject a different HEAD before any source or test is read, sandbox starts, or model request is sent.
- Require exact matching without resolving revision expressions or prefixes. Keep existing behavior without the flag. Preserve the final HEAD check.
- Demonstrate that a changed repository between lookup and repair cannot substitute a different test or source even if their names match. A matching commit alone never grants execution permission.

## Try it

Run catd locate next_hour --repo ./fixture on a trusted synthetic repository. Review the source and both suites at the returned base commit before allowing execution. Set REVIEWED_COMMIT to that full ID and use the approved paths with the [independent check](phase-18.md).

~~~bash
catd --json repair 'Fix rollover' --repo ./fixture --expect-head "$REVIEWED_COMMIT" --file clock/rules.py --test spec/logic_test.py --holdout independent.py --model candidate --port 18153
~~~

The comparison uses the full lowercase SHA from Git. A mismatch records a failed run with no model calls. The option only checks the revision. Review the repository identity and paths separately. The command still reads committed blobs, ignores uncommitted edits and rechecks HEAD before publication.

## Offline trial

A changed test at the same path caused a stale lookup to fail without calling the model. On a fresh 108-file synthetic repository, the host located a function and visible test among four same-name decoys, checked the paths against the known fixture, and passed the lookup commit and trusted holdout to repair. With an explicit four-attempt allowance and 1,024 completion tokens, Qwen3-4B-Instruct-2507 produced a patch on attempt three that passed the visible rollover test and all 24 holdout inputs. The run took 1.98 seconds and reported 786 input and 61 output tokens. No human correction or checkout edit occurred. This extra attempt was a separate experiment from the two-attempt benchmark.
