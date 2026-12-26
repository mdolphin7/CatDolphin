# Phase 7 offline delegation

## Acceptance criteria

- Require explicit per-project limits for two local workflows, drafting a report and drafting a reply from synthetic numeric observations. Reject missing permission, excess input and unsupported workflows. Revocation must survive restart.
- Record each decision, workflow, request identifier, policy revision and outcome atomically. Never persist raw observations or draft text. A duplicate request must not create another run, even under concurrent delivery. Reject conflicting reuse of an identifier.
- Verify decisions after restart and confirm the dashboard reflects the runs without inventing token usage. Use no model, network or external action.

## Try policy storage

[Set up the CLI](../README.md#set-up-the-cli) first so the shell can find `catd`. Run both examples in that same shell.

Before using an existing ledger, close older clients and back up the ledger. The first positive policy limit upgrades earlier schemas to version 6. The first recorded draft decision upgrades any earlier schema to version 7, even when the policy denies the draft. Clients without support for the new version cannot reopen the ledger.

The policy command stores limits only. Use a fresh ledger and an existing project directory.

~~~bash
(
  set -eu
  export CATD_DB="$(mktemp -d)/demo.sqlite3"
  catd policy --project . report
  catd policy --project . report --limit 3
  catd policy --project . reply
  catd policy --project . report --limit 0
  catd policy --project . report
)
~~~

A missing policy returns revision 0 and limit 0. A positive limit allows up to 100 observations per draft depending on the selected value. Setting zero disables that workflow. Each change appends a revision. Repeating the current value keeps its revision. The ledger stores canonical directory paths, so a replacement directory at the same path inherits the policy. Revoke limits before reusing paths. The local ledger owner is trusted.

## Try a local draft

Use a fresh ledger for synthetic progress percentages, oldest first. No message leaves the process except through local output.

~~~bash
(
  set -eu
  export CATD_DB="$(mktemp -d)/demo.sqlite3"
  catd policy --project . report --limit 3
  catd policy --project . reply --limit 2
  echo '[60,90,40]' | catd draft --project . report sample-1
  echo '[90,40]' | catd draft --project . reply sample-2
  catd decision --project . sample-1
  catd dashboard --project .
)
~~~

The report shows the range 40–90% and latest value 40%. The reply compares 40% with the previous 90%. These are deterministic templates. The dashboard shows two completed runs without model usage.

Input is a JSON array of 1–100 integers from 0 through 100, up to 1,024 bytes. Malformed input fails before a decision. Each valid new request commits its decision and run events together. Denial records a failed run and returns a nonzero exit code. Success records local generation, even if stdout later fails. Nothing is sent or approved.

Use a non-sensitive request ID unique within the project. Identical retries reuse the run while the policy revision is unchanged. After any change to that workflow, including revocation and re-enabling, use a fresh ID. Conflicting reuse fails. The decision command returns the original outcome, revision, workflow and run ID. The ledger stores request IDs and a SHA-256 digest of the ordered percentage bytes for matching retries. Short sequences can be guessed. Use synthetic inputs only and keep the ledger private.

## Offline acceptance

On macOS, main at 1a2aa07 passed formatting, strict Clippy, 101 Rust tests, 19 Python checks and the release build. Rust line coverage was 96.44%. Both examples above ran against fresh ledgers.

- Four simultaneous copies of each of two requests produced one report run and one reply run. After revocation, two new requests produced two recorded denials. The four runs produced eight journal events and no model calls.
- Twelve policy writes in three groups of four produced three revisions. The test suite also checked conflicting retries and rollback of a decision, run and schema upgrade when the finish event failed.
- In a separate shared ledger, a note and a numeric lookup learned before the upgrade remained usable after both drafts. The lookup returned 125 on line 2 and the previously verified local worker job remained done.

This exercise covers only synthetic progress summaries and local policy enforcement. It does not evaluate free-form writing, autonomous replies, external delivery or access to business systems.
