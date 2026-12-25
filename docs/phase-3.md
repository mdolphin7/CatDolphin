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

Run returns a JSON hit with the original line, excerpt and answer, or a null hit requiring a different approach. Missing skills fail. Input comes from stdin. The project selects a namespace for the rule and cannot establish which project supplied the input. Only the current delimiter and at most one prior delimiter are stored under the project and field in a versioned namespace distinct from user notes. Failed validation preserves the previous rule. Successful relearning replaces it. The teach command below can supply examples from fresh lookups.

## Local measurement

In a single macOS release run, 12 new synthetic sources placed limit on lines 1, 2, 3, 5, 8, 9, 10, 11, 13, 16, 19 and 32. Each had repeated old_limit = 8 before the target and last_limit = 51 after it. The target values started at 101 and increased by 7. The skill returned 12 exact values with matching evidence, with median CLI latency 6 ms and no model calls. It abstained on four separate controls covering duplicate, nonnumeric, changed-format and absent fields.

On the same 12 positive inputs, catd ask --verbatim with local Qwen3-4B-Instruct-2507 Q4_K_M, llama.cpp b13678, seed 42 and temperature zero returned 5 exact supported answers with 2.859 s median latency and 27,260 reported tokens. The question was “What is limit? Return only the exact value in text and cite its line.” The skill receives a structured key and the baseline receives natural language. Seven fewer results needing correction on these inputs is a proxy for intervention. This excludes setup effort and does not establish general task performance or Phase 3 completion.

## One-step rollback acceptance

A successful change of delimiter retains exactly one prior format for that project and field. Relearning the active format or rejecting bad examples must preserve that history. Rollback restores the previous format once, across restarts. Forget removes both formats. Concurrent learners must serialize their updates. No examples, answers or provider messages enter the stored rule.

After learning a different format, run `catd skill rollback limit --project .` to restore the previous one. A missing predecessor returns an error without changing the skill. Existing single-format records work unchanged. Versions before rollback support cannot run a rule with history and can overwrite it when relearning. Use the updated CLI for all writers.

## Learning from completed lookups

The next acceptance gate is one explicit training command with three synthetic input texts and no supplied answers. Run three bounded lookup tasks against the selected loopback model. Require one exact citation per result and independent verification of all three source, line and answer combinations before replacing any rule. Invalid evidence, failed calls and cancellation must leave the prior skill usable. Preserve usage and final states without journaling input, answers or examples. Verify reuse after restart without a running model.

Use an offline model served by a trusted loopback endpoint. The three source strings are explicitly supplied on stdin and their excerpts may reach that server. The project selects where the resulting skill is stored. Use synthetic data and avoid secrets.

```bash
export CATD_DB="$(mktemp -d)/demo.sqlite3"
export PATH="$PWD/target/release:$PATH"
printf '%s\n' '["limit = 3","limit = 11","limit = 24"]' | catd teach limit --project . --model local --port 18158
printf 'old_limit = 1\nlimit = 125\n' | catd skill run limit --project .
catd status
unset CATD_DB
```

Use the alias configured on your server. Teach accepts a JSON array of three nonblank strings up to 64 KiB each, 256 KiB in total. Each lookup has at most three requests, 512 requested output tokens across those requests and 15 seconds of model time. Each request is capped at 171 output tokens or the remaining allowance, whichever is smaller. Missing completion counts spend that request cap and are recorded as usage gaps. The parent succeeds in the same transaction as rule promotion. The receipt is published afterward with the bounded output writer. If output stalls, the CLI exits with an error and the committed rule remains available. Check status before retrying. Child success means the answer was literally cited. The parent independently checks the setting and can reject the batch even when all three child runs succeeded. No past journal entries are mined. This is opt-in learning for numeric settings only.

The macOS release build used the same local model and 12 synthetic cases above. Three new lookup tasks took 1.654 seconds and six model calls (815 input and 74 output tokens). Across separate CLI processes the learned rule scored 12/12 with exact evidence, abstained on all four controls and required no additional model tokens. Median lookup time was 6.1 ms. The direct model baseline scored 5/12 with 27,260 tokens and a 2.848 second median. This measures a narrow repeated task with a known field name. No human intervention times were measured.

## Repeatable acceptance check

Use an unseen field and twelve new values. Count one simulated intervention per positive task that requires a correction to its answer or cited line. Require the learned rule to return every exact answer and citation, abstain on four negative controls, reduce corrections even after charging one setup action, and add no reported inference calls after training. A provider or harness outage must not count as a quality improvement. Record both paths' timing and token totals, including training separately. This is a narrow synthetic gate for numeric settings only.

With a trusted local endpoint running, use the same release binary for both paths.

```bash
python3 -B evals/skill.py --model local --port 18158
```

The script uses temporary ledgers, only synthetic data and the explicit field workers. It returns nonzero on an inconclusive run or a missed gate. The comparison counts corrections against exact reference values and lines. An empty answer, invalid citation count, unseen citation, absent literal or exhausted step budget counts as a correction when usage is complete. Provider errors, subprocess timeouts and missing usage make the comparison inconclusive. It does not measure human time. The direct model receives a natural-language question, while the learned rule receives a field name. Both operate on identical source text.

On macOS at commit 777d3c6 with Qwen3-4B-Instruct-2507 Q4_K_M and the settings above, the direct path scored 6/12 with six simulated corrections, 4,834 tokens and 490 ms median latency. Training took 1.251 seconds and 887 tokens. Reuse scored 12/12 with no corrections, no further reported usage and 5.4 ms median latency. All four controls produced null hits. Counting setup as one action reduced simulated interventions from six to one. The scoped numeric lookup gate passed. General skill discovery and arbitrary task automation are outside this result.

The merged acceptance suite at 255e2dd reproduced 12/12 exact skill hits, four abstentions and 6/12 exact direct answers on macOS. Training used 887 tokens. Median reuse latency was 5.4 ms. This completes the bounded numeric-setting milestone.
