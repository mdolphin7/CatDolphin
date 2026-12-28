# Phase 45 · Verify a pair through downstream callers

Use [pair verification](phase-43.md) when two functions in a reviewed Python file depend on common project code. Review the [shared dependencies](phase-28.md) and each task's [independent checks](phase-27.md) at the same pinned commit. Supply the plan on stdin. No new flag is needed.

For example, two inventory functions may both import a policy while separate callers check packing and shipping. Include these fields in the packing task of the [external plan](phase-20.md).

~~~json
{
  "shared_modules": ["policy.py"],
  "holdout_modules": ["packing_gateway.py", "packing_price.py"]
}
~~~

List the same policy in the shipping task and supply its own reviewed caller paths. Use the two approved names explicitly.

~~~bash
catd --json repair packed_units --also shipped_units --plan-stdin --verify-pair \
  --repo /absolute/path/to/fixture --model candidate --port 18153 \
  --attempts 4 --max-output-tokens 1024 --timeout-secs 45 < reviewed.json
~~~

The shared paths must match exactly, including case. List order does not matter. Mismatched selections fail before dispatch. The host compares the captured source and shared module bytes before replay. Each task may name up to four dependencies total. Only that task's independent suite receives its declared private modules. Every staged dependency must load. The model still sees the source imports and visible diagnostics. Independent checks and module bodies are never added to its prompt.

Inspect the exit status and integration result. Only a successful pair delivers the [combined patch](phase-44.md). Dependencies remain read-only inputs to the repair process. Both edits still target one file. No changes are written to the checkout.

## Offline comparison

Eight synthetic batches used two tasks each, a shared policy, two private callers per task and 100 unrelated files. Four batches used different functions and shifted positions. In each incompatible case a downstream check depended on the previous behavior of the other function. Each task had four attempts, 1,024 completion tokens and 45 seconds.

| Model | Set | Tokens per batch | Compatible seconds individual → pair | Incompatible seconds individual → pair |
| --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507 | Inventory | 498 | 2.03 → 2.30 | 1.81 → 2.08 |
| Qwen3-1.7B | Inventory | 505 | 1.55 → 2.04 | 1.51 → 1.78 |
| Qwen3-4B-Instruct-2507 | Weights | 544 | 1.85 → 2.32 | 1.87 → 2.05 |
| Qwen3-1.7B | Weights | 551 | 1.52 → 2.00 | 1.56 → 1.79 |

The previous CLI declined pair verification with dependencies. The baseline used ordinary batches, where all 16 repairs passed separately. Pair verification accepted the four compatible batches and withheld combined patches for all four conflicts. Each delivered diff passed Git's application check. The individual patches and token counts stayed identical with two calls per batch, no retries and no manual edits. Times exclude model startup.
