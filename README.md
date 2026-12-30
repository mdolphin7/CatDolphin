# CatDolphin

A self-evolving personal AI agent, starting with a local record of what ran and what it cost.

Use the Rust CLI to [ask a local model about one file](docs/ask.md) and inspect the exact lines it cited. Use [repair](docs/repair.md) to reproduce a Python assertion failure at Git HEAD and generate a tested patch in isolation. The run ledger tracks parent and child work and records model usage across restarts.

[Setting skills](docs/phase-3.md) learn numeric lookups from three approved inputs and can run offline. [Project memory](docs/phase-2.md) stores explicitly selected notes across restarts. [Local model evaluations](evals/README.md) cover exact answers and source citations separately.

[Set up the CLI](#set-up-the-cli) before trying the offline workflows. You can [schedule a synthetic task](docs/phase-4.md), [verify a local worker result](docs/phase-5.md), [watch the terminal dashboard](docs/phase-6.md), or [explore exported task graphs](docs/phase-11.md). The [delegation demo](docs/phase-7.md) uses explicit project limits to draft progress reports and replies from synthetic percentages. It never sends them.

Ask [several questions about the same documents](docs/phase-15b.md#ask-several-questions-about-the-same-files) in one terminal session with per-answer citations and token usage.

Try [local file questions in a browser](docs/phase-15c.md) with a trusted offline model, synthetic files and per-answer token usage.

Check [up to eight configuration rules](docs/phase-66.md) across Python and JavaScript or TypeScript modules at a reviewed commit without a model.

Preview [source changes across two commits](docs/phase-37.md) locally without a model. After reviewing both revisions, you can [ask about the changes](docs/phase-38.md) with commit-specific citations and [compare the exports side by side](docs/phase-40.md).

[Select and confirm a reviewed repair](docs/phase-20.md#choose-and-confirm-in-one-terminal) in a single terminal. Inspect the pinned definition and public assertion before authorizing isolated tests.

Run [an offline project repair](docs/phase-19.md) by task name. The host locates candidate files in a disposable synthetic repository and requires independent tests before showing a patch. [Verify two repairs across files](docs/phase-46.md) with an independent integration suite. [Watch a verified pair](docs/phase-52.md) or [start a reviewed batch](docs/phase-36.md) from one terminal or open [a repair batch in the Run explorer](docs/phase-34.md) to see each task, retry and reported token count.

## Set up the CLI

Install stable Rust and a C compiler for bundled SQLite. Run these commands from the repository root in a POSIX shell. The queue and worker demos require the release build. Keep this shell open for the examples.

```bash
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
```

## Ask questions in a terminal

Select a trusted synthetic Git checkout and a trusted offline model once.
The [read-only session](docs/phase-87.md) pins HEAD, shows cited locations
and usage for each question. Type /follow QUESTION to reuse the last search
term, /clear to forget it, or /quit to exit.

~~~bash
catd chat --repo ./fixture --model candidate --port 18153
~~~

Use /trace SYMBOL to inspect a Python caller chain locally. For multi-file review, [pin both revisions in chat](docs/phase-87.md#review-changes-across-files) after previewing the diff.

## Try a live repair

With an existing trusted offline model and a working [sandbox](docs/repair.md), replace the alias and port below. The [trial](docs/phase-54.md) creates a disposable project, repairs two functions and checks them together.

~~~bash
python3 -EsB ui/workbench/run_batch.py --trial --model candidate --port 18153
~~~

Open the printed loopback URL for progress and token counts. The JSON result stays in the terminal. Your checkout is unchanged.

## Start the local task workbench

After building the release binary, run the [workbench](docs/phase-13.md) from a trusted checkout with Python 3.9 or newer.

~~~bash
python3 -I ui/workbench/app.py
~~~

Open the printed loopback address and try **report 30 65 90**. Use synthetic progress values only. This temporary session runs local draft templates and shows their history. Stop it with Ctrl+C.

## Try the ledger without a model

[Set up the CLI](#set-up-the-cli) first. The commands below record caller-supplied observations and need no API key. A fresh temporary database makes the example IDs reproducible.

```bash
export CATD_DB="$(mktemp -d)/demo.sqlite3"
catd start "Weekly report"
catd start "Check source notes" --parent 1
catd record 2 --call-id example-1 --model demo --input 1200 --cached 400 --output 80 --cost-microusd 2400
catd status
catd dashboard --project .
catd finish 2 succeeded
catd finish 1 succeeded
catd events --after 2 --json
catd status --at 3 --json
unset CATD_DB
```

On Windows, use `target\release\catd.exe` and set `$env:CATD_DB` to a fresh file. For a persistent installation, use `cargo install --locked --path .`.

## Understand the ledger

- **Location**. The global `--db` flag overrides `CATD_DB`. Both accept filesystem paths. SQLite URI filenames starting with `file:` are rejected before setup. The default is `catdolphin/ledger.sqlite3` under the user's local application data directory. Use a private directory. Labels, model names and call IDs are stored in plain text. Keep secrets out of them.
- **Runs**. IDs are local to the database. Start children only under running parents. Finish children first. A run ends as `succeeded`, `failed` or `cancelled`. A child failure leaves the parent's outcome up to the caller. Active means registered and unfinished. The ledger does not probe operating system processes.
- **Usage**. Pass a stable call ID within each run. An exact retry is a no-op, including after closure. A conflicting retry fails. Cached input is part of input. Cost is an optional integer in millionths of a US dollar, capped at one million USD per observation. Omitting cost marks a call unpriced. Explicit zero means free. Totals include each reported call once across the full ledger. A run without reports has unknown usage.
- **Integration**. Add `--json` to any command for structured success output. Errors go to stderr with a nonzero exit code. Poll `events --after N --limit 100` using the last received sequence number. [Replay run status](docs/phase-6.md) with `status --at N` through event N. Pages contain at most 1,000 events. UTC timestamps are for display, sequence numbers define order.

## Development

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

[Phase 0 acceptance criteria](docs/phase-0.md) · [Phase 1 acceptance exercise](docs/phase-1.md) · [Design and roadmap](docs/architecture.md) · [Apache 2.0](LICENSE)

### Coverage and review

The Ubuntu check runs the tests under LLVM instrumentation and fails below 85% line coverage of production code. Test files are excluded. Download the Cobertura report from the **rust-coverage** artifact. To publish to GitHub Code Quality, first enable the service, then set the repository variable CATD_PUBLISH_COVERAGE to true. This optional job handles same-repository PRs and main. The required Ubuntu check enforces the threshold independently. PR tests run against the merge, while coverage uses the exact PR head. LLVM and Cobertura can count executable lines differently.

To reproduce the threshold with stable Rust, run the following from the repository root.

```bash
rustup component add llvm-tools-preview
cargo install --locked cargo-llvm-cov --version 0.9.4
cargo llvm-cov --locked --ignore-filename-regex '(^|/)tests/' --fail-under-lines 85
```

Review [the contribution guidelines](AGENTS.md) before submitting changes.
