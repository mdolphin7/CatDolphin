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
A rejected question also clears the term. Slash commands count toward the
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
