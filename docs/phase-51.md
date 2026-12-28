# Phase 51 · Compare a bounded model handoff

Use this offline evaluator to ask whether a second model could recover a task after two initial [unchanged replies](phase-50.md). It runs two real controls and projects a third strategy from their measured calls. It never changes routing, sends a failed conversation to another model or authorizes a repair outside the synthetic fixture.

## Run the comparison

Build the release CLI. Use a working [sandbox](repair.md) and two distinct model aliases on trusted offline loopback servers. Keep the servers and decoding settings fixed. The aliases identify requests in the ledger. They cannot authenticate the model weights.

~~~bash
python3 -B -m evals.handoff \
  --primary small-local --primary-port 18153 \
  --secondary large-local --secondary-port 18154
~~~

One temporary project holds four development tasks and four separate held-out tasks. Each model runs every task with the same pinned plan, four attempts, 1,024 completion tokens and 45 seconds per task. Independent downstream suites check inputs 0 through 55. Each batch has its own ledger. The evaluator checks call order, run IDs, model aliases and usage against the task reports. It emits no source text, prompts, responses or patches.

## Read the result

- The measured arms account for all inference. The top-level actual call count includes calls with missing usage. Reported tokens include cached input once. Review missing and invalid counts before comparing costs.
- The simulation keeps the primary run unless its first two replies both left the original line unchanged. In that case it uses exactly those two calls followed by up to two calls from the fresh secondary control. Neither initial reply produced a patch. A secondary success on its third or fourth call cannot count. Simulated usage is split by role and costs no additional inference.
- An incomplete control prevents projection. The evaluator also abstains if the remaining budget would change a secondary request's 512-token cap or if the measured full task durations, rounded up and added for a switch, exceed 45 seconds. This conservative check can exclude feasible cases. It does not predict actual handoff latency or account for loading a model.
- The lost lists identify every previously verified task the simulation missed. Losing any success from either control yields a regression. More verified tasks requires retaining all successes and beating both controls in that group. No result changes the default policy.

## Offline results

The two controls ran with the installed Qwen3-1.7B and Qwen3-4B-Instruct-2507 models, loaded sequentially with greedy decoding and seed 42. No manual corrections were made. The development group came from the earlier unchanged-edit study. The held-out group covered quota, time rounding, rewards and cyclic indexing.

| Group | Strategy | Verified | Calls | Retries | Tokens | Measured seconds |
| --- | --- | --- | --- | --- | --- | --- |
| Development | Primary | 0/4 | 16 | 12 | 5,130 | 3.97 |
| Development | Secondary | 3/4 | 8 | 4 | 2,329 | 5.12 |
| Development | Simulated | 3/4 | 14 | 10 | 4,066 | — |
| Held out | Primary | 0/4 | 16 | 12 | 5,108 | 3.62 |
| Held out | Secondary | 4/4 | 8 | 4 | 2,316 | 5.45 |
| Held out | Simulated | 3/4 | 14 | 10 | 3,863 | — |

The two measured arms used 48 calls and 14,883 tokens. The simulated handoff missed a quota repair that the secondary control verified only on the fourth call. In this sample the secondary alone verified more tasks with fewer tokens. No automatic handoff was enabled.

As a separate validation, a temporary loopback fixture replayed exact primary request prefixes and ran fresh secondary calls within the original CLI budgets. Both groups matched the projected success sets, call counts, retries and reported tokens. That validation required another 10,238 primary tokens and 2,798 secondary tokens. Replayed usage is excluded from this additional spend. Replay time omits earlier inference and cannot establish a speedup.
