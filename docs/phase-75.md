# Check integration inputs in a watched repair

Use the [reviewed external plan](phase-46.md) and a trusted offline model.
Run the wrapper from the CatDolphin checkout with a current release build.

~~~bash
python3 -EsB ui/workbench/run_batch.py packing shipping --verify-pair \
  --preflight-integration --repo /absolute/path/to/fixture \
  --model candidate --port 18153 --attempts 4 --max-output-tokens 1024 \
  --timeout-secs 45 < reviewed.json
~~~

Open the temporary address printed on stderr. The terminal starts the [input
check](phase-74.md) and continues into both repairs if it passes. Only the CLI
reads the plan. The fixed trial rejects this option.

If the reviewed integration suite or a required module is unavailable, the
parent fails and the viewer shows two repairs not started. No model request
is made. The viewer shows unknown tokens because it received no usage report.
Check the terminal error and nonzero exit status. There is no JSON on stdout
in this case. A failed parent alone cannot identify the cause.

## Offline validation

With a missing suite or private dependency, each watched run stopped in about
0.69 seconds. Without the check each case used 572 tokens over two calls on
Qwen3 4B Instruct 2507 and 2,926 tokens over eight calls on Qwen3 1.7B.
Valid inputs preserved those call counts and usage. Integration passed on 4B
and was skipped after both individual repairs failed on 1.7B. No manual edits
were needed. Timings exclude model startup and use zero display delay and linger.
