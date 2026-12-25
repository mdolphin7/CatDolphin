# Phase 2 acceptance

- Save one explicitly supplied note under an existing project directory and a key. Reject blank and oversized values.
- Read it in a new CLI process. The same key in another project must remain independent.
- Only an explicit request may send a selected note to the model. Never include other notes or treat a note as file evidence.
- Replace and forget a note, then verify absence after restart. Preserve ledger accounting and never copy the note into the event journal.

## Try it without a model

Use a new ledger for this exercise. From the repository root after building the release binary, run these commands in a POSIX shell.


```bash
export CATD_DB="$(mktemp -d)/demo.sqlite3"
printf '%s\n' 'Prefer concise summaries' | target/release/catd memory put style --project .
target/release/catd memory get style --project .
target/release/catd memory forget style --project .
unset CATD_DB
```

The three commands start separate processes. A second put replaces the same key. Get fails if the key is absent. Forget returns whether it deleted a row. Add --json to read structured results.

Before forgetting the note, optionally add --project . --memory style to a catd ask invocation for a file under this directory. Before recall, the CLI opens the resolved in-project target and checks the requested path and open file identity. A retargeted link detected during capture fails before any model request. A successful request sends the selected text to the configured model as untrusted context. Model output may repeat the note. File evidence still comes only from the selected snapshot. No notes are automatically saved or sent.

## Scope and limits

The scope is the canonical, existing UTF-8 directory path. Symlinks to the same directory share notes. Moving a project changes the scope and reusing the old path can expose its old notes. This is a single-user namespace, not access control. Keep the ledger private, use trusted directories and avoid secrets. Keys and notes are nonblank, single-line UTF-8 text of at most 256 bytes each. Put reads stdin until EOF or the size limit and accepts one trailing LF or CRLF.

The first put upgrades the ledger to schema 3. Back up the ledger and close older clients before writing a note. Older binaries cannot reopen it. Notes and paths are stored in plaintext, separate from events. Forget removes the live row. It cannot erase backups, prior model requests or storage remnants.

## Offline checks

The CLI tests use synthetic projects and fresh SQLite files. They cover cross-process recall, scoped replacement, deletion, input limits, both legacy versions, concurrent handles and rejection of changed schemas. A loopback fixture inspects both model requests and verifies selection and citation behavior.

The merged release build at 31c355d passed 71 Rust tests and 13 Python checks on macOS with 96.37% Rust line coverage. The two-project demo recalled separate values for the same key, then confirmed that deleting one left the other available.
