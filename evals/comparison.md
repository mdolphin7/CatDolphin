# Compare local models

Run one offline llama.cpp server at a time. Use the same CatDolphin release binary, runtime build, quantization, model settings, task list and machine throughout a comparison. Supply a verified local GGUF file. The example uses llama.cpp b13678 with prompt caching and optional reasoning disabled. Different templates may handle reasoning differently.

```bash
llama-server --offline --no-ui --host 127.0.0.1 --port 18153 -m model.gguf -a candidate -c 4096 -np 1 --temp 0 --seed 42 --reasoning off --no-cache-prompt
```

In another terminal run the following from the repository root with Python 3.9 or later. Use a unique model alias and output path for each run. Only use an endpoint you trust. Streaming probes and synthetic tasks are sent to that port.

```bash
cargo build --release --locked
python3 -B evals/compare.py --model candidate --port 18153 > candidate.json
python3 -B -m unittest discover -s evals
```

The default suite reuses the five development questions and three transfer probes from [local.py](local.py). To add two small Python arithmetic repairs, pass the optional flag --repair with a binary supporting catd repair on macOS or Linux with a working sandbox. Use --binary to select the executable. The harness creates temporary Git repositories and gives each task two attempts. Success requires a nonempty verified patch, one original failing test and unchanged checkout files. No generated patch is run outside CatDolphin. These checks measure behavior on the visible examples and do not prove general correctness.

- The three streaming requests measure first visible text in milliseconds and the server's reported decode speed in tokens per second. Missing metrics are null. Failed probes report timeout or probe_failed and do not prevent the task suite from running. They warm the server and are excluded from task totals.
- Completed lookups measure CLI success. Correct citations and exact supported answers are scored separately. The harness counts repairs retried and recovered from decoded model responses.
- Median task seconds include CLI startup and verification. Reported tokens include failed tasks and count cached input once. Tokens per success divide reported tokens by successful tasks and are null for no successes, subprocess timeouts, missing usage or a task with no decoded responses. Calls that never return a decodable response may be absent from the ledger.
- The command emits one JSON object and exits successfully for a completed comparison even when tasks fail. A subprocess timeout scores a failed task with exit code 124 and retains recorded usage. Check rows with zero responses for service or sandbox failures. Harness setup failures exit nonzero. Track peak server memory separately with a platform profiler. Repeat measurements before choosing a default model.

To exercise the optional repair path without weights, set CATD_REPAIR_BINARY to the absolute path of a trusted repair-capable binary before running unittest. A loopback fixture first proposes a wrong edit, then a correct one. The test requires an actual sandboxed repair, matching receipt and ledger response counts, and the combined token usage of both attempts. Without this variable only the pure benchmark tests run.
