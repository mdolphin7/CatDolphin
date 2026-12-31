# Require both ends of a caller trace

Use a trusted synthetic checkout and a trusted offline model. First inspect the [visible caller links](phase-26.md) without inference. Then ask for two citations and require them before publication.

~~~bash
catd locate rental_days --repo ./fixture --callers
catd --db ./trial.sqlite ask 'Which downstream assertion exercises rental_days? Include two distinct citations in lines for the return inside rental_days and the final test assertion.' --repo ./fixture --callers --require-chain-citations --model candidate --port 18153
~~~

The flag leaves the question, prompt, model budget and report format unchanged. It adds two checks.

1. Before inference, require one untruncated visible chain through at least one wrapper to one downstream assertion. Reject branches, repeated symbols, duplicate visible definitions, extra visible uses of imported names and missing adjacent returns. This narrow filter accepts simple single-line expressions. Each return and assertion needs uninterrupted search context from the start of its file with no quotes or backslashes. Non-ASCII text, decorators and visible wildcard imports in participating files and extra uses of a function name in its defining module also block publication. Even comments, annotations or multiple valid tests can prevent publication. A direct test of the original function cannot substitute for the downstream assertion.
2. Before printing JSON, require exact observed citations to both the original return line and the linked assertion. Missing evidence fails the run with no answer on stdout. Calls already made remain in the ledger. There is no extra inference or automatic retry.

The [offline viewer](phase-56.md) can display successful reports. Keep reports private. The check covers retrieved physical lines at the pinned commit. Bounded text searches can miss definitions and bindings. No code runs from the checkout. Review the reasoning separately, since a model can cite both lines and still draw a wrong conclusion.

Direct test hints and downstream chains have separate limits. Grouped imports
can fill the 32 direct hints and set `candidates_truncated` without truncating
the downstream chain. Strict requests still reject overflow of single-import
direct tests or the caller trace. Both observed endpoint citations remain required.
