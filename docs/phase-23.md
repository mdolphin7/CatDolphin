# Phase 23 · Opt-in, project-scoped repair hints

## Acceptance criteria

- Recompute the Phase 22 seed, development and transfer checks before a trial. Require both independent groups to qualify with no lost successes. Accept no external reports, programs or hint strings.
- Bind the strategy to the generated project's canonical path, pinned commit, approved plan, task family, local endpoint, model alias and catalog. Retain only a scope digest, strategy label and verified counters in memory. Show the decision, clear the strategy on exit and require fresh qualification after restart.
- Compare four new tasks in the same synthetic checkout against the unmodified control. Roll back immediately if guidance loses a passing task. Keep the original model and sandbox limits and never reveal the holdout. Leave ordinary repair commands unchanged.
- Test rejection, isolation, rollback and cleanup. Measure both local models with identical budgets and report calls, retries, latency, usage and manual corrections.

## Try the pilot

Use the [offline experiment setup](phase-22.md) with a trusted model server and a release build from this checkout. Run from the repository root with the local alias and port.

~~~bash
python3 -B -m evals.pilot --model candidate --port 18153
~~~

This command creates one temporary synthetic repository. It runs the seed and paired evaluation from Phase 22. Only after both groups qualify does it try the selected hint on four additional cyclic tasks. The operator authorizes this fixed experiment by invoking it. The command accepts no external project, plan, report or hint. It has no effect on ordinary repairs.

Check the JSON seed and groups for the strategy and evidence. The process stores only the fixed label and a digest binding the project, reviewed plan, commit, model alias, port, task family and hint catalog in its one-use slot. Counts remain in the trial report. Changing the alias or port invalidates the grant. This does not identify model weights behind an unchanged endpoint. Use the same trusted server for the entire trial.

Every pair has fresh ledgers and the same budgets. The pilot checks the current commit before each pair. A lost success immediately stops subsequent guided trials. Any error aborts the run. The grant is consumed before use and a restart requires fresh qualification. The report is for inspection only. There is no persistent strategy store or global activation.

| Pilot decision | Meaning |
|---|---|
| not_qualified | No eligible recovery or insufficient evidence. No pilot calls were made. |
| rolled_back | Guidance lost a baseline success. Remaining trials were skipped. |
| no_gain | The pilot completed without meeting the benefit threshold. |
| benefit | The pilot passed the same no-regression and benefit checks as evaluation. |

## Offline checks

With the same settings as Phase 22, Qwen3-1.7B qualified its conditional strategy. On the four pilot tasks it went from 2/4 to 3/4 verified repairs. Calls fell from ten to seven, retries from six to three and tokens from 2,787 to 2,157. The two arms each took about 3.51 seconds. The prior-turn task recovered and the two-position ring task failed in both arms. No manual correction was made.

Qualification itself used 55 calls and 16,883 tokens in 19.65 seconds, far more than the 630 tokens saved on the four guided tasks. Qwen3-4B-Instruct-2507 used 23 calls and 5,923 tokens in 17.64 seconds for qualification. Its modulo strategy failed the checks and no pilot task received it. The pilot is a small, single-family correctness experiment, with no demonstrated net cost savings.

In a separate stress check, the same small model qualified but lost the first additional case when the cycle started at five. The control passed in three calls and guidance failed after four. The pilot returned rolled_back and skipped the remaining three cases. This regression is a reason to keep ordinary repairs unchanged.
