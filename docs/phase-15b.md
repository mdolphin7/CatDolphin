# Phase 15B · Read-only questions across files

## Acceptance criteria

- Support two to four explicitly selected files in one ask session. Use a shared call limit, output allowance and deadline.
- Keep tool access confined to captured text. Publish the file number, local line and snapshot digest for each cited excerpt. Never join unterminated lines across file boundaries.
- Reject unseen citations, incompatible modes and aliasing with the ledger or output. Preserve the existing single-file and independent comparison behavior.
- Exercise cross-file lookups with a local model on synthetic inputs. Check exact answers, source attribution, model calls, usage and unchanged inputs.

## Try a shared question

Use a trusted offline model as described in [the ask guide](ask.md). In a disposable directory, create two synthetic files and substitute the local model alias and port.

~~~bash
printf 'route = Alpine' > routing.txt
printf 'Alpine = Italy' > destinations.txt
catd --db demo.sqlite ask 'Which country does route point to? Cite the final assignment.' --across --file routing.txt --file destinations.txt --model candidate --port 18153
~~~

The command always prints a JSON receipt. Each evidence entry includes a one-based file number in argument order, a one-based line within that file, the observed excerpt and the SHA-256 digest of that file at capture. The model uses a single sequence of global line numbers. The host maps citations back to their original files. File names are omitted from the prompt. A read can span a file boundary. Only combine files you trust to share the same context.

Each file must be nonempty UTF-8 of at most 256 KiB. Snapshots are read sequentially. They represent the captured bytes and may differ from the current files. A citation shows which excerpt was seen. It cannot establish that every source was consulted or every inference was correct. Use --verbatim for literal matching. Use --compare separately for two isolated model sessions. Memory and proposed edits are unavailable with --across.

## Ask several questions about the same files

Start one read-only session with two to four trusted synthetic documents.
Keep your ledger and redirected output separate from the inputs.

~~~bash
catd chat --file timeline.txt --file releases.txt --file runbook.txt --model candidate --port 18153
~~~

Ask a complete question on each line. For example, ask which service has
an active alert, then ask which team owns the build named in the active
alert. Type /quit to exit. Each question gets a new run, up to six calls,
1,024 completion tokens and 45 seconds. The session accepts up to 32 lines.
Repository commands are unavailable.

If the model returns an invalid action, stops with an incomplete choice or
uses all six calls without an answer, the CLI reports the failed run and its
usage. With terminal input and output, you can ask a new question or inspect
the snapshots locally. There is no automatic retry. Repeat /rows for each
restricted question. A plain question can use all selected files. JSON and
redirected sessions exit unsuccessfully on these failures. Other errors,
including invalid citations, still end the session.

The CLI captures each file once at startup. Restart to see edits. Keep the
paths available for output checks. A question can share excerpts from all
selected files with the trusted local model. It never forwards previous
questions, answers or file paths. Terminal output quotes each cited excerpt
with its file number and local line. Use --json for one receipt per answer
with snapshot digests and per-run usage. Check the evidence before relying
on an answer, especially when a conclusion spans multiple documents.

### Check the total cost of several questions

When you split a question into smaller steps, ask each one independently.
For example, check the active build, its owner and the owner's runbook entry.
Review each answer before using it in a later question. Each step has a
separate budget, so a longer sequence can cost more than a single question.

After two or more questions, a normal text-mode exit shows session totals
and the distinct cited line numbers in each file. The totals include failed
turns that returned to the prompt. Local inspection commands and unrelated
ledger runs do not count. Missing usage makes the reported token total
incomplete. The line list includes only actual citations. It cannot verify
that separate answers form a correct chain. JSON output remains per turn.

### Extract one cited fact per question

Use --extract when a report needs exact phrases from different documents.
Choose one snapshot row for each question after inspecting the sources.
For example, start a session with four synthetic handoff files.

~~~bash
catd chat --extract --file alerts.txt --file owners.txt --file actions.txt --file deadlines.txt --model candidate --port 18153
~~~

If the relevant global rows are 2, 5, 8 and 11, enter these lines.

~~~text
/rows 2 What is the affected service? Reply with its name only.
/rows 5 Who is the owner? Reply with the owner name only.
/rows 8 What is the next action? Return the exact action phrase only.
/rows 11 What time is the update due? Return HH:MM only.
/rows 2,5,8,11
~~~

Each question has its own budget. Only the selected row can supply evidence.
The last line assembles a local source brief. No question is generated or
replayed. A missing selection or multiple rows for a question stops the
session before inference. An answer absent from its cited excerpt fails the
run and stops the session without publishing that answer. Earlier outputs
remain visible. Check the exit code and every field before using a report.
JSON answers carry verification set to literal_match. This checks an exact
substring. For answers containing ASCII digits, extraction also rejects cuts
inside digit runs, after a sign or decimal point before a number, and around a
period, comma, colon, slash, hyphen or underscore between digits. For example,
15 alone cannot match +15, and 09 cannot match 09:20. A separate occurrence
of 15 in that row can still match. This limited text check cannot establish
units, interpret every numeric format or distinguish two names on one line.

In eight synthetic handoffs Qwen3 4B Instruct returned all four expected
phrases and citations in every split workflow. Qwen3 1.7B did so in two.
Splitting used 14,714 tokens on 4B versus 3,936 for eight single questions.
The extra questions accounted for the improvement. The literal check can
withhold an unsupported answer but cannot improve a model's reasoning.

### Submit independent questions as one batch

For a repeatable handoff, pipe exactly two to eight reviewed question lines
into chat with --extract and --batch followed by the expected count.
Confirm that the row numbers still refer to the intended evidence each time.
Use only operator-written questions. Never pipe document or model output
into the command as instructions.

~~~bash
catd chat --extract --batch 4 --file alerts.txt --file owners.txt --file actions.txt --file deadlines.txt --model candidate --port 18153 <<'QUESTIONS'
/rows 2 What is the affected service? Reply with its name only.
/rows 5 Who is the owner? Reply with the owner name only.
/rows 8 What is the next action? Return the exact action phrase only.
/rows 11 What time is the update due? Return HH:MM only.
QUESTIONS
~~~

To reuse reviewed row numbers, optionally put a single header before the
questions. For two documents, replace both placeholders with the full
lowercase SHA-256 digests from the reviewed snapshots in --file order.

~~~text
/snapshots FIRST_SHA256 SECOND_SHA256
/rows 2 Which service?
/rows 4 Which owner?
~~~

Use one space between fields and include every document. An earlier file
can shift later row numbers even when none of its rows are selected. Get
the digests from a local source brief or hash the files when reviewing them.
The header checks the captured bytes, including line endings. It does not
count toward --batch or enter model requests. A mismatch stops the batch
before any run starts. Review changed files and row numbers before replacing
the digests. Omitting the header leaves the batch unpinned.

The entire input including EOF must arrive within ten seconds. Each question line
must supply one row and a question. Blank lines, extra commands, missing
questions and invalid rows fail before any model call. Each question runs
independently against the same snapshots with its own standard budget.

A successful batch prints one JSON object containing the parent run_id,
ordered answers with their own evidence and usage, and aggregate usage.
Missing usage counts remain explicit. Only child runs incur model usage.
A failed extraction stops the batch without publishing earlier answers.
The ledger retains attempted work. Always check the exit status before
using the JSON, since interruption or output failure can occur during
delivery. If a lock blocks a model usage write, the batch fails and retries
that accounting entry as part of closing the child. It never resends the
model request. If the ledger remains locked after a bounded retry, discard the
output. Usage may be incomplete. Once the lock clears, use catd status with the same ledger to check
for unfinished runs. After confirming the process has exited, mark any
unfinished children failed before marking the parent failed with catd finish.
Without --batch, answers still stream one at a time.

### Assemble a local handoff

In document chat, type /rows with **only** the global row numbers to collect
up to eight source lines in your chosen order. For example, after checking
an alert, ownership list, runbook and deadline, you might enter

~~~text
/rows 2,5,8,11
~~~

The brief quotes the original snapshot lines with file and line numbers,
SHA-256 digests and the run IDs of earlier answers that cited each line in
this session. An empty list means no such citation. It says nothing about
whether the model saw that line. JSON returns a brief array with row and
cited_by fields. Review the excerpts before sharing them. The brief excludes
questions and generated answers and makes no model call. It creates no run
and leaves the next question independent. Adding a question after the row
numbers still sends that question to the model.

### Find and select evidence

Type /find Birch to search the snapshots locally for that exact, case-sensitive
substring. Each hit shows a global row number in brackets, its file number,
local line and quoted text. This command makes no model request, creates no
run and does not change future questions. Use a literal of up to 256 bytes.
More than 32 hits, a matching line over 512 characters or output over 64 KiB
stops the session without partial search results.

To inspect a possible connection locally, type /links 21,82,137 with two
to eight distinct global row numbers from the same session. The command
quotes those rows in your chosen order and lists the words shared by each
neighboring pair. It compares case-sensitive runs of Unicode letters,
numbers and underscores without normalization. Repeated words appear once.
An empty list means no shared words. Common words can match by coincidence.
This comparison cannot establish ownership or another factual relationship.

JSON returns rows with snapshot digests and links with from, to and shared.
The command does not call the model, create a run, count as a citation or
restrict subsequent questions. Each command counts toward the session limit.

Use the bracketed numbers to narrow one question after inspecting the hits.

~~~text
/find Birch
/rows 2,4 Which team owns the active build? Cite both supporting lines.
~~~

Select one to eight distinct nonblank rows of up to 512 characters each.
The model receives the question, file line ranges and only the selected
excerpts when it reads or searches. The next ordinary question can read all
files again. A local search never counts as a model observation. The terminal
shows which selected rows reached the model and which were not cited.
In JSON, selected_rows contains the global row numbers you chose.
The observed_rows array contains the global indices of selected rows that
the model received in full through read or find during this question. Each
index appears once, in selection order. Only evidence contains cited
excerpts. The uncited_rows array includes both unseen rows and rows seen
but not cited. Seeing a line does not establish that the model used it or
that the answer is correct.

For example, if you select rows 4, 1 and 3, the model sees rows 3 and 4,
and it cites only row 3, the receipt reports selected_rows as [4, 1, 3],
observed_rows as [4, 3] and uncited_rows as [4, 1]. Only row 3 appears in
evidence.

## Offline verification

Run from the repository root with the release CLI and the same local server.

~~~bash
python3 -B evals/local.py --model candidate --port 18153 --across
~~~

The suite splits the Phase 15 synthetic inputs into two or three files without adding trailing newlines. The scorer checks the exact answer, file number, local line, excerpt, digest and unchanged inputs. The initial prompt passed 12/14. Moving the line ranges before the question yielded 14/14 with Qwen3-4B-Instruct-2507 on llama.cpp b13678, temperature zero, seed 42 and a 4096-token context. The final pass used 47 calls, 15,607 reported tokens and 16.47 seconds with no manual corrections. These are development examples on one model. Separate CLI tests exercise four files, mixed line endings, changes after capture, unseen citations and budget exhaustion.
