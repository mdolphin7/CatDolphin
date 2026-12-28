# From observations to autonomy

One local controller owns the record of delegated work. The public Rust interface is `Ledger`. The CLI drives the local model through Tokio and records measured, missing or invalid usage for each model attempt, including interrupted requests. A future TypeScript dashboard can read status snapshots and follow the event cursor.

## Operational contract

The SQLite database stores current run states and a journal. Each command acquires a write transaction before checking the state, so concurrent clients cannot both win a conflicting transition. A unique run and call pair prevents double billing. An event insertion failure rolls back the command. Status aggregates the recorded calls in a single snapshot. This favors a simple auditable design over fast queries on large histories. Benchmark before caching totals.

New ledgers start at SQLite user version 1. The first missing usage event or positive gap summary marks the ledger as version 2 in the same transaction. The first explicit note write transactionally adds the project notes table and promotes either version to version 3. The first queue insertion promotes a ledger to version 4 with notes and job history. The first worker assignment adds the assignment table and upgrades version 4 to 5. The first positive draft limit adds policy history and promotes earlier ledgers to version 6, creating intervening tables as needed. The first draft decision, including denial, installs the decision table and advances the ledger to version 7. Later usage gaps preserve versions 3 through 7. Older clients then refuse to reopen it to prevent inaccurate totals. Unknown versions fail closed. The journal is an application log, with no tamper protection. The local owner is trusted. A network adapter will need authentication, authorization, scoped access and independent validation of results. A successful run records the caller's report. It cannot grant permission to send, publish or execute anything.

## Roadmap

| Phase | Deliverable | Evidence for moving on |
|---|---|---|
| 0 | Local run ledger and CLI | Restart, concurrency and accounting tests |
| 1 | Bounded agent loop and tools | Verified output on a real task under an explicit budget |
| 2 | Memory | Relevant, scoped context survives restart and can be removed |
| 3 | Skill learning | Held-out tasks need less intervention without quality loss |
| 4 | Scheduled and event-driven work | Deduplicated intake, recovery, cancellation and escalation |
| 5 | Remote workers | Independently verified results, stale replies rejected |
| 6 | Control center | Live run tree, usage, approvals and replay |
| 7 | Personal delegation | User-defined limits and auditable outcomes across workflows |
| 8 | [Shared execution engine](phase-8.md) | Multiple tasks share enforced budgets and retain independent verification |
| 9 | Skill improvement | Candidate skills improve held-out results with rollback and explicit promotion |
| 10 | Remote cooperation | Separate nodes exchange bounded work and reject stale or unauthorized results |
| 11 | Visual control center | A local task graph matches ledger usage, review state and replay |
| 12 | [Workflow integration](phase-12.md) | Scoped adapters demonstrate auditable delegation with synthetic events |
| 13 | [Local task workbench](phase-13.md) | Submit a synthetic task, inspect a local result and reopen history |
| 14 | Progress and interruption | Confirm cancellation and preserve peer progress and recorded usage |

Use synthetic inputs and local simulations until real infrastructure and actions are explicitly authorized.

The SQLite application ID is the four-byte marker CATD. On open, CatDolphin compares the stored tables and indexes with the bundled schema, allowing CRLF or LF. Unmarked v1 and v2 ledgers with the original definitions receive the marker transactionally. A foreign ID, unexpected database object or incompatible definition stops the open. Back up customized databases before upgrading. This check guards against accidentally choosing the wrong file, not malicious owners.

## Local execution boundaries

The ask and repair loops own deadlines, interruption and action dispatch. A per-run session enforces model call and output allowances. The shared model client in src/model.rs handles loopback HTTP, JSON and SSE and records reported, incomplete or invalid usage before either loop accepts a model action. The source module operates only on an in-memory snapshot and tracks which excerpts can be cited or replaced. Neither module can write the source or mark the run successful.
