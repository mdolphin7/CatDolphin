# Phase 3 acceptance

The first candidate learns one non-executable lookup rule from explicitly approved examples. It must infer a setting delimiter, reproduce exact answers and supporting lines, and validate an independent example before storage. Do not retain example text or values. Use only an explicitly selected project and key.

A fresh process must apply the rule to unseen input, abstain on missing, ambiguous or malformed settings and support removal. No action may execute code or call a provider. Measure correct answers, interventions, tokens and elapsed time against the same baseline on held-out tasks before claiming the phase. Verify rollback and project isolation.

## First experiment

Build the CLI with cargo build --release --locked. Use a disposable ledger because learning uses the Phase 2 version 3 store.

```bash
export CATD_DB="$(mktemp -d)/demo.sqlite3"
export PATH="$PWD/target/release:$PATH"
printf '%s\n' '[{"source":"limit = 3","line":1,"answer":"3"},{"source":"limit = 11","line":1,"answer":"11"},{"source":"limit = 24","line":1,"answer":"24"}]' | catd skill learn limit --project .
printf 'old_limit = 8\nlimit = 125\n' | catd skill run limit --project .
catd skill forget limit --project .
unset CATD_DB
```

Learn reads a JSON array of three user-approved examples, up to 256 KiB in total. Two examples determine the format and the third checks it. Each source and each run input is limited to 64 KiB. Use an explicit field of 1–32 lowercase ASCII letters or underscores. Supported forms are x = 1, x=1 and x: 1, with one to six ASCII digits. Lines are numbered from one. Values are compared as text. This is a flat text convention, without sections, nesting or comment semantics.

Run returns a JSON hit with the original line, excerpt and answer, or a null hit requiring a different approach. Missing skills fail. Input comes from stdin. The project selects a namespace for the rule and cannot establish which project supplied the input. Only the current delimiter and at most one prior delimiter are stored under the project and field in a versioned namespace distinct from user notes. Failed validation preserves the previous rule. Successful relearning replaces it. Learning directly from completed agent tasks remains future work.

## Local measurement

In a single macOS release run, 12 new synthetic sources placed limit on lines 1, 2, 3, 5, 8, 9, 10, 11, 13, 16, 19 and 32. Each had repeated old_limit = 8 before the target and last_limit = 51 after it. The target values started at 101 and increased by 7. The skill returned 12 exact values with matching evidence, with median CLI latency 6 ms and no model calls. It abstained on four separate controls covering duplicate, nonnumeric, changed-format and absent fields.

On the same 12 positive inputs, catd ask --verbatim with local Qwen3-4B-Instruct-2507 Q4_K_M, llama.cpp b13678, seed 42 and temperature zero returned 5 exact supported answers with 2.859 s median latency and 27,260 reported tokens. The question was “What is limit? Return only the exact value in text and cite its line.” The skill receives a structured key and the baseline receives natural language. Seven fewer results needing correction on these inputs is a proxy for intervention. This excludes setup effort and does not establish general task performance or Phase 3 completion.

## One-step rollback acceptance

A successful change of delimiter retains exactly one prior format for that project and field. Relearning the active format or rejecting bad examples must preserve that history. Rollback restores the previous format once, across restarts. Forget removes both formats. Concurrent learners must serialize their updates. No examples, answers or provider messages enter the stored rule.

After learning a different format, run `catd skill rollback limit --project .` to restore the previous one. A missing predecessor returns an error without changing the skill. Existing single-format records work unchanged. Versions before rollback support cannot run a rule with history and can overwrite it when relearning. Use the updated CLI for all writers.
