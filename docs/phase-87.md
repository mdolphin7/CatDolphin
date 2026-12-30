# Ask independent questions in one terminal

Start a trusted offline model and use a trusted synthetic Git checkout whose
committed source can be shared with that model. Keep the ledger and any
redirected output outside the checkout. Replace the example values below.

~~~bash
catd chat --repo ./fixture --model candidate --port 18153
~~~

The terminal displays the pinned commit. Type a question containing one
snake_case name, put one literal in backticks, or use adjacent English words
for [Python function inference](phase-59.md). For example, try these lines
in a checkout that defines page_limit and zone_size.

~~~text
What number does page_limit return?
/follow Where is it used?
/clear
What is the zone size?
/quit
~~~

Each question starts a fresh [repository lookup](phase-17.md). Ordinary
questions are independent. Type /follow followed by a space and a question
to reuse only the last successful search term, including an inferred Python
name. CatDolphin prefixes the new question with that term and retrieves
fresh evidence at the pinned commit. The expanded question must fit within
4,096 bytes. A new topic replaces the previous term. Use /clear to forget it.
An invalid command or ambiguous question also clears the term. Slash commands count toward the
32-line limit. No transcript or previous model answer is forwarded or saved
in the ledger.
The terminal and model server may retain their own logs. CatDolphin reads
committed source without executing it. It never edits the checkout. A valid
citation identifies observed evidence and does not guarantee a correct answer.

Each answer shows cited paths and lines, a run ID, reported input plus output
tokens, calls and missing reports. Cached tokens count once. A missing report
means the total is incomplete. Use the global --json flag for one repository
receipt per successful question with its own usage object and no prompts.

The session reads at most 32 lines, including blank lines, with a maximum
of 4,096 UTF-8 bytes per question. Each turn permits six model calls,
1,024 output tokens and 45 seconds for inference. Lookup has a separate
10-second timeout. If Python name inference fails at the interactive prompt,
retry with a literal in backticks. With piped input or JSON mode, restart
with the corrected question. EOF, /quit and Ctrl+C end the session. A changed
HEAD, other lookup error, invalid response or oversized input stops processing. Check
the exit code before consuming output. Start a new session to change commits.

## Trace a Python function to its downstream test

In an ordinary repository session, try the following with a function that
has a single visible chain of return wrappers to a downstream assertion.

~~~text
/trace used_blocks
/follow Which calculation does the downstream test exercise? Cite both the original return and the final assertion.
/clear
~~~

The trace uses the [strict caller checks](phase-57.md) on the pinned commit.
It prints the source return, intermediate callers and final test location
without a model request or ledger run. The terminal also lists candidate
assertion and import locations for tests that directly import the original
function. These hints come from the same search. They grant no permission to
run tests and cannot replace the downstream assertion in a follow-up answer.
JSON mode returns the same lookup as
catd locate with --callers. The links are lexical hints. No code runs.
A missing or ambiguous chain stops the session without a trace.

Only an explicit /follow sends a new question about this trace to the model.
Each such turn retrieves the chain again and requires citations to both ends.
If the model leaves out an endpoint, the terminal withholds its answer,
marks the run failed and shows usage. You can explicitly /follow again
with the same strict checks. Earlier trace output remains available. A regular question or /clear resets trace mode.
Change review sessions do not accept /trace.

## Review changes across files

Preview the changes locally first. Review all displayed source and removed
lines before sharing the eligible diff with a trusted offline model. Use the
full lowercase base and head commit IDs from the [preview](phase-37.md).

~~~bash
catd changes --repo ./fixture --base FULL_BASE_ID
catd chat --repo ./fixture --model candidate --port 18153 --changes-since FULL_BASE_ID --expect-head FULL_HEAD_ID
~~~

Ask independent questions such as “Do the producer and consumer still agree?
Cite both versions of each file.” The session stays on that diff. Use /diff to
inspect the local evidence without a model request or a new
ledger run. It shows quoted lines with before/after and changed/context
labels. The bracketed number is the evidence row for this diff. The number
after the file name is the source line. For example, [4] after changed
service.py:2 means evidence row 4 is line 2 of the new service.py. Use these
row numbers to check the answer or ask a more specific question. A local
preview does not count as a model observation.

In JSON mode this command emits a preview object like catd changes,
with files instead of an answer and usage. It counts toward the 32-line
limit. A preview can show only omissions or lines too long for model
citations. In either case, questions fail before inference. Use /quit to
exit. Each question rebuilds the bounded evidence and
uses the [same citation checks as a single change question](phase-38.md).
If the model omits a required side, the terminal identifies the missing side
and reports the failed run and usage without showing the answer. Ask another question or inspect /diff.

This recovery requires terminal input and output in both trace and review
modes. It never retries automatically. Each new question has its own budget.
JSON and redirected sessions still stop on a missing citation. Other errors
such as a changed commit stop the session. Check the ledger for failed runs.

Use /diff MAX_WAIT to show only changed lines containing that identifier.
This local filter preserves the full preview's bracketed numbers. It checks
source text, including comments and strings, using ASCII token boundaries.
It skips context and does not search file names. The omission count still
refers to the full preview. JSON returns base, head, symbol, omitted and
matches with original indices. No matches means no eligible changed line
matched. Use /lookup for unchanged code.

**The filter does not restrict the next question.** Review the full diff
before sharing it, or explicitly choose rows for one question as below.

### Compare field names across files locally

Use /diff to find the changed rows for each stage of a data flow. Supply
one before,after pair per file in flow order. For example, if a producer
uses rows 14 and 16, an adapter uses 2 and 4, and a consumer uses 6 and 8,
type this command in the pinned review session.

~~~text
/keys 14,16,2,4,6,8
~~~

The terminal compares each written key to the next read key, separately
before and after. A mismatch such as after [16] topic != [4] category
points to the two rows to inspect. JSON includes both commits, the omission
count, the selected evidence and a list of links. A mismatch is a reported
result. Invalid selections and unsupported shapes stop without a report.

Choose two to four distinct files. The first stage writes a single key,
the last reads one, and each intermediate stage maps one key to another.
Supported lines include Python returns like return {"label": event["topic"]}
and single-parameter JavaScript or TypeScript export const arrow functions
with a direct bracket read or a parenthesized object expression. Keys must
be quoted ASCII identifiers. Dynamic keys and extra fields are unsupported.

This local text comparison creates no run, sends no model input and executes
no code. You specify the connections. The check cannot establish whether
these lines execute, whether the files are connected, or whether the values
have compatible types. The next question keeps its normal scope.

### Compare integer settings locally

In a pinned change review, use /diff to find the bracketed row numbers.
Enter /rows with **no question** to compare one to four before,after pairs.
For example, if rows 1 and 2 change a server limit and rows 3 and 4 change
its client counterpart, enter the following.

~~~text
/rows 1,2,3,4
~~~

Each pair must contain two changed lines with the same file and identifier.
Use each file and identifier combination once. Supported lines include
Python LIMIT = 40 and JavaScript or TypeScript export const limit = 40;
with canonical unsigned decimals below 2^53. The local report gives each
literal and its signed change (after minus before). JSON includes values,
selected evidence, both commits and the omission count. An invalid pair
rejects the whole request. This checks selected text only. It cannot prove
runtime values or compatible units. No code runs and no model is contacted.
Adding a question after the numbers still requests a model answer.

### Ask about selected rows

For one focused question, choose up to eight distinct bracketed numbers
from /diff. Include at least one changed row from each side that has changes.
For example, after checking the preview you could type

~~~text
/rows 2,4,14,16 What were the old and new limits in each file?
~~~

Only selected excerpts are available to read or search for that question.
The model still receives your question, the original row numbers and the
total row count. The next ordinary question uses the full diff again.
All preview limits and citation checks still apply. JSON receipts for these
questions include selected_rows. The terminal quotes cited lines for direct
comparison because a valid citation can accompany an incorrect value.
Coverage counts still refer to the full preview. Do not rely on a subset
for a complete review.

For an ordered value check, list the evidence numbers in the desired order
and ask for comma-separated unsigned decimal integers. When every selected
row is a changed assignment cited exactly once, CatDolphin compares the
answer with the literals in **selection order**, regardless of citation order.
For example, if rows 2 and 4 contain LIMIT = 18 and LIMIT = 27, the answer
27, 18 to /rows 2,4 triggers a warning. The original answer stays visible.

The check accepts simple uppercase Python assignments and JavaScript or
TypeScript export const assignments, with one canonical decimal per row
below 2^53. JSON adds selected_literal_order with matches or differs. An
absent field means the comparison was unavailable. This checks the text of
individual lines only. It cannot establish runtime values, units, intended
ordering or whether the answer addresses the question. It makes no model
request and does not change the run outcome.

To inspect a related setting outside the diff, type /lookup MAX_WAIT in
change review. This explicitly searches eligible committed source at the
pinned HEAD, including unchanged files. Use it only if matching source
lines are safe to display locally. The command shows up to 32 matching
lines without adjacent context. A larger result fails without partial output.
It accepts one ASCII identifier of up to 256 bytes and uses the repository
search's ASCII token boundaries and [review path filters](phase-37.md).
The filters are heuristic. Zero matches cannot establish absence.

After /diff or /diff SYMBOL, a text lookup labels matching HEAD locations
from the most recent preview with their original row number and changed or
context status. An unnumbered match may simply fall outside that preview.
Only /rows explicitly selects evidence for a question. Change review excludes
test paths under the review filters. Use /trace in a separate repository
session to inspect Python test links.

A lookup counts toward the session line limit. It creates no run and sends
nothing to the model. The next question still sees only the reviewed diff.
JSON mode returns head, symbol and matches. These are local text matches,
not verified bindings or model citations.

The terminal labels each cited location before or after. It counts distinct
changed lines cited out of all changed lines in the preview. Uncited counts
are grouped by file and side. Context lines do not count. A replacement
contributes a removed line and an added line. Use /diff to inspect gaps.
The omitted file count is separate. Unchanged files are outside the diff. Filters can exclude files entirely. Neither a zero
omission count nor a valid citation guarantees a complete review. JSON mode
returns each change receipt with its own usage object.
