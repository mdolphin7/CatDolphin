# Local model acceptance checks

Use a trusted loopback server serving an instruction model with JSON mode. Run from the repository root with Python 3.9+ after building the CLI. Change the model name, port or path to match your installation. This opt-in suite sends only its synthetic tasks to the configured server. A server may forward them or incur costs, so use an offline model for local results.

```bash
cargo build --release --locked
python3 evals/local.py --model qwen-eval --port 18148
python3 evals/local.py --model qwen-eval --port 18148 --stream
python3 evals/local.py --model qwen-eval --port 18148 --probes
python3 evals/local.py --model qwen-eval --port 18148 --chains
```

Each case starts a fresh CLI and ledger. Success requires a successful exit, an exact value after trimming outer whitespace, precisely the expected supporting line and excerpt, and unchanged source bytes. The summary separates answer and citation accuracy. A relevant line alone does not establish that the answer is correct. Ledger calls count measured responses. Add unreported_calls to include attempts without complete usage, including interrupted requests. Timing includes process startup. A nonzero exit flags a failed case or a harness error. Routine CI uses deterministic fixtures without model downloads.

The four synthetic chain tasks link a node to a cluster and then a port across 48 lines. The scorer checks the final port and its source line. It does not require a specific search strategy. These cases informed prompt tuning, so report them separately from the transfer probes.

## Document questions

~~~bash
python3 -B -m evals.documents --model candidate --port 18153
~~~

This offline comparison runs one direct lookup and two questions that depend on
three records across three synthetic 48-line documents. Each question runs once
with full file access and once with fixed, known /rows evidence. Both runs use
the same documents and question, fresh ledgers and the normal chat budgets.
The selected mode assumes a reviewer already knows the row numbers. It does
not measure the effort of discovering them.

The report separates publication, exact answers after lowercasing and trimming,
and complete citations. Each required citation must match the snapshot digest,
file number, local line and excerpt. Selected answers must also retain the global
row indices. The observed count measures selected rows delivered to the model.
Only supported means both correct and completely cited. Missing usage leaves the
token total unknown. Failed turns count toward calls and elapsed time. A zero
process exit means the comparison ran, even if no answers passed.

## Multi-file change review

Run the paired review benchmark against a trusted offline model after a release build.

~~~bash
python3 -B -m evals.review --model candidate --port 18153
~~~

Each disposable Python project migrates a producer, adapter and consumer to new event keys.
One migration is compatible. The others break the adapter input or output contract.
An unrelated metrics change separates the relevant lines across pages. Both arms use
the same pinned commits, question and budgets with fresh ledgers. The selected arm
supplies the six known evidence indices explicitly. This measures review with operator
assistance. It does not measure autonomous evidence discovery.

Read the JSON by expected verdict and mode. A published answer scores correct only
for the expected label after trimming and lowercasing. Complete requires all six exact
old and new citations. Supported requires both. Rejected answers count toward calls
and time. Missing usage makes the token total unknown. The report omits answer text
and source. A successful process exit means the comparison ran. Check supported for
individual task outcomes.

## Initial measurements

Apple M4 Max, llama.cpp b13678, Qwen2.5 Instruct Q4_K_M, temperature 0, seed 42, context 4096, one slot. Each result is a single pass. The five development tasks informed the prompt changes. The three additional probes were run separately. These small sets cannot establish general accuracy.

| Model | Suite | Exact and supported | Correct citations | Median seconds | Decoded responses |
|---|---|---:|---:|---:|---:|
| 0.5B | Development | 3/5 | 5/5 | 0.107 | 10 |
| 0.5B | Development SSE | 3/5 | 5/5 | 0.096 | 10 |
| 0.5B | Probes | 0/3 | 2/3 | 0.096 | 6 |
| 1.5B | Development | 4/5 | 5/5 | 0.165 | 10 |
| 1.5B | Development SSE | 4/5 | 5/5 | 0.174 | 10 |
| 1.5B | Probes | 0/3 | 3/3 | 0.227 | 6 |

These first results preceded the fix that retains the first search literal. After that change the 1.5B model passed 1/3 probes, including the field beyond page one. The 0.5B model still passed 0/3. For example, returning a whole assignment when the task asks for a value fails the exact test. The CLI checks source provenance, while this harness scores a narrow set of factual claims. Neither certifies arbitrary free-form answers.

## Edit proposals

```bash
python3 evals/local.py --edits --model qwen-eval --port 18148
```

These five synthetic cases use proposal mode. The evaluator checks the original range, applies the returned lines only in memory, and compares the candidate to an independent expected result. JSON cases must pass the CLI syntax check and Python's normalized value comparison. The Rust case requires an exact line change. The evaluator never executes generated code.

With the final range instructions and exact decimal comparison, 0.5B passed 1/5 (11 responses) and 1.5B passed 2/5 (12 responses) in each of three runs. The earlier 1.5B result was 3/5 before adding the explicit range constraints. Both produced the requested Rust constant change. Neither repaired the trailing comma or correctly updated the JSON object. A syntactically valid replacement can still be wrong. Keep human review in the workflow.

To compare bounded hints learned from a verified recovery, see the [offline transfer experiment](../docs/phase-22.md).

Try the [one-use repair pilot](../docs/phase-23.md) to test eligible hints on four additional synthetic tasks.

To check a lower attempt limit on separate synthetic tasks, see [retry evaluation](../docs/phase-33.md).

Compare the same retries with and without [duplicate reply compaction](../docs/phase-48.md).

Compare two offline controls with a [bounded handoff simulation](../docs/phase-51.md).

Check for lost successes and qualification costs in the [grouping strategy experiment](../docs/phase-58.md).

For composed repairs and all-in token counts per verified pair, see [two-stage workflows](../docs/phase-77.md).

Test a verified rule on new tasks and counterexamples with the [offline reuse probe](../docs/phase-80.md).
