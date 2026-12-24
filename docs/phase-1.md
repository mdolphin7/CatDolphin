# Phase 1 · Bounded local agent

The roadmap milestone is a real task under explicit limits with independently verified output. The CLI supports questions and edit proposals over a single text snapshot and [verified Python repairs](repair.md) in isolated Git snapshots. A trusted local server provides the model. See [the CLI guide](ask.md) for the protocol and [the local evaluations](../evals/README.md) for known failures.

## Acceptance exercise

From a clean repository root, build the CLI and start a trusted local model. The following example sends a question and selected excerpts of the public project manifest to that server. Review the file and confirm it is safe to share first. Substitute the model and port as necessary.

```bash
cargo build --release --locked
target/release/catd ask 'Which license is specified in this manifest? Return only the exact value in text and cite its line.' --file Cargo.toml --model qwen-eval --port 18148 --max-steps 4 --max-output-tokens 256 --timeout-secs 15 --verbatim --json
```

Compare the returned value and cited line against the package license in Cargo.toml. Confirm the source has not changed and check reported calls in the ledger. A literal match is necessary for this exercise. It does not establish that the model selected the correct field.

On macOS with llama.cpp b13678, seed 42 and temperature 0, Qwen2.5 1.5B Instruct Q4_K_M returned Apache-2.0 and the correct line in two responses. The 0.5B model failed the literal check. Both models produced the expected Rust constant edit in the separate proposal suite. The JSON edit failures and transfer cases are reasons to keep the user in charge of applying edits.

## Ask failure boundaries

- A stopped, failed or successful run preserves committed observations. A hard kill may leave an active run. After checking the process has exited, close that run manually and start a fresh request. The CLI does not retain private transcripts for automatic resumption.
- The host rejects unsupported tools, missing evidence, incomplete streams and invalid usage. The model can request a different window within the selected snapshot. It cannot select other files, run a shell, apply edits or publish results.
- Model calls have time, step, response size and requested output bounds. There is no guaranteed monetary ceiling or general sandbox for arbitrary programs. JSON syntax correction gets one additional attempt within the same limits.

General-purpose command execution, authenticated remote providers, full session resumption and automatic patch application remain separate work. Do not infer those capabilities from this milestone.
