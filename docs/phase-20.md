# Phase 20 · Run a reviewed project task

## Acceptance criteria

- Select a Python task by symbol from a bounded plan explicitly supplied on standard input. Never read an authorization file from the checkout automatically. Bind the canonical repository, full commit, goal and permitted paths.
- Require exactly one matching implementation and test candidate before running a sandbox. Reject unknown or duplicate fields, invalid paths, hidden and visible path overlap, stale commits, missing or ambiguous links and conflicting CLI options.
- Preserve the existing sandbox, test identities, independent verification, usage accounting, budgets and final commit check. Never publish a plan patch with missing usage. Keep default lookup read-only.
- Exercise multiple tasks in one disposable synthetic repository using the release binary and real offline model. Check unchanged inputs, failure cases and prompt isolation.

## Run by task name

Use a disposable trusted synthetic Git repository, a [working sandbox](repair.md) and a trusted offline model. Review the commit, code, tests and goals before supplying the plan. Keep the plan outside the repository. Its contents explicitly authorize testing those paths at that commit. Never pipe a model response, repository file or locate receipt into this option as authorization.

Replace the placeholders with the canonical absolute path and full lowercase commit ID. Both entries refer to the same reviewed snapshot.

~~~json
{
  "root": "/absolute/path/to/fixture",
  "base": "FULL_COMMIT_ID",
  "tasks": [
    {"name":"rollover", "symbol":"next_hour", "goal":"Fix hour rollover", "file":"clock.py", "test":"test_clock.py", "holdout":"checks/hour.py"},
    {"name":"steps", "symbol":"add_two", "goal":"Increase the value by two", "file":"step.py", "test":"test_step.py", "holdout":"checks/steps.py"}
  ]
}
~~~

### Choose and confirm in one terminal

From the CatDolphin root on macOS or Linux, build the release CLI and start a trusted local model. Use Python 3.9+ and a terminal. Keep the plan, ledger and any redirected output outside the synthetic checkout.

~~~bash
python3 -I ui/repair.py --repo /absolute/path/to/fixture --model candidate --port 18153 < reviewed.json
~~~

Type a listed task name such as rollover or its displayed number. For example, choose 1 and check that the preview names rollover before typing repair 1. Check the commit, definition and public assertion locations, then type the exact confirmation shown to start isolated repair. Any other response cancels. Add --verify-pair to select two names or two numbers in order and confirm both. Use the numbers shown for this run, since the menu only lists eligible tasks. A cross-file integration plan requires this option and automatically checks integration inputs before inference.

For [independent repairs](phase-24.md), add --batch. Enter two to eight distinct task numbers in the order you want them run. For example, enter 2 1 and inspect both locations before typing batch 2 1. Each task starts from the same commit. The JSON keeps successful patches separate and failed receipts empty. A partial failure returns a nonzero exit. Inspect patch_overlaps before reviewing patches together. Plans with an integration suite require --verify-pair and cannot use --batch.

The picker uses the same bounded plan bytes for preview and repair. Prompts use the controlling terminal. Standard output carries the repair JSON. Each task gets two attempts and 45 seconds. The CLI repeats its own checks and never applies the patch to your checkout. Use CATD_DB to select a ledger. Review the plan separately before starting, including goals and private suites omitted from the preview.

After a successful run the picker shows changed lines on the terminal. Redirect stdout to a file outside the checkout to keep the complete JSON for review. The preview omits unchanged context, escapes special characters and skips diffs whose preview exceeds 2 KiB. Independent repairs stay separate even if their edits overlap. A jointly verified pair shows only the combined diff. Failed or cancelled runs have no preview. Nothing is applied. For the same preview with the CLI, use catd --json repair with --review-patch for a reviewed model repair with terminal stderr.

For a single reviewed model repair, check stderr for the run state, attempt outcomes in order, reported tokens, calls and missing usage reports. For example, independent_failed followed by repeated means a candidate failed independent checks and the model proposed the same patch again. Missing reports leave the token total incomplete. If the summary is unavailable, inspect the ledger. Only use a patch after a successful exit. Paired runs include per-task outcomes and usage in their JSON report.

### Inspect one step at a time

Preview the task names before choosing one.

~~~bash
catd list-tasks --repo /absolute/path/to/fixture < reviewed.json
~~~

The JSON shows the current reviewed commit, names and symbols in plan order, and the two integration task names when present. A plan with an integration suite requires [both named tasks and explicit pair verification](phase-46.md). The preview checks the plan structure, repository and commit without opening a ledger, contacting a model or running tests. It does not verify file availability or authorize a repair. Supply the reviewed plan again to run a task.

To inspect the approved source and public test before running a repair, choose one task by name.

~~~bash
catd list-tasks --repo /absolute/path/to/fixture --locate rollover < reviewed.json
~~~

This read-only lookup checks HEAD before and after searching the committed tree. It requires one [candidate](phase-17b.md) matching the plan and reports the definition, import and assertion locations without excerpts. A missing, ambiguous or mismatched link stops the lookup. The result is a text match. It cannot establish that tests pass. For integration plans, inspect either member by name and explicitly select both for the actual repair.

~~~bash
catd --json repair rollover --plan-stdin --repo /absolute/path/to/fixture --model candidate --port 18153 < reviewed.json
catd --json repair steps --plan-stdin --repo /absolute/path/to/fixture --model candidate --port 18153 < reviewed.json
~~~

Each example selects one task. Use [reviewed batches](phase-24.md) to select several in one invocation. The plan is limited to 64 KiB and 1–32 tasks. Names and symbols use ASCII identifiers of up to 128 and 256 bytes respectively. All paths follow the existing repository-relative Python restrictions. A holdout path cannot be a visible source or test anywhere in the plan. The operator is responsible for keeping the holdout independent and excluding its contents from visible files and goals. This local CLI assumes a trusted operator, repository and model endpoint. The plan is neither signed nor a global access-control policy for other CLI commands.

The selected task must have exactly one [candidate pair](phase-17b.md) matching both approved paths. Alternative imports, ambiguous matches or a holdout that also matches the test naming and call patterns can prevent selection. The sandbox limits the edit to the named top-level function and rejects nested helper edits. The model receives the selected goal, source and visible test. Missing usage prevents further attempts and patch publication. The [independent suite](phase-18.md) runs separately. Review the resulting patch before applying it yourself.

## Offline trial

One plan selected three tasks in a 121-file synthetic checkout, with four same-name decoy definitions per task. Under four attempts, 1,024 completion tokens and 45 seconds per task, Qwen3-4B-Instruct-2507 verified all three patches in 5 calls, 1,280 reported tokens and 3.58 seconds. Qwen3-1.7B verified only the threshold patch in 9 total calls, 2,640 tokens and 3.93 seconds. Both runs used the same known examples from Phase 19, required no manual corrections and left the checkout clean. This checks task selection and verification on a small trusted project.
