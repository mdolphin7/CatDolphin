# Phase 0 · Foundation

An operator should be able to inspect a run tree after a restart and see which work is active, what it cost and which observations are missing. The same operations should be available to future local and remote executors through a Rust library.

## Exit criteria

- Start a root or child run. Only running parents accept children. Close leaves first.
- Journal every accepted mutation with ordered IDs and UTC timestamps. State and events commit together.
- Record usage per model call, including cached input and optional cost. Retried identical events are harmless. Conflicting retries fail.
- Display all runs and totals in human-readable or machine-readable form. Distinguish unknown usage from zero.
- Support isolated temporary databases and durable per-user storage outside the checkout.
- Test reopening, invalid transitions, rollback, duplicate delivery, conflicting writes and CLI behavior. Enforce formatting, lint and tests in CI. Build downloadable binaries on main.

## Scope

This milestone records work performed by a caller. It never runs prompts or tools. A later executor will report observations through the ledger. Model selection, execution permissions and recovery of interrupted processes belong to Phase 1. Provider authentication, messaging and automatic skill changes are outside this milestone.
