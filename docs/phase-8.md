# Phase 8 · Shared execution engine

## Acceptance criteria

- Drive file questions and isolated repairs through one model turn API. Bound requests and cumulative output per run. Record usage before exposing an action to a task.
- Verify with synthetic loopback responses that a retry sees only the remaining allowance. Missing completion counts consume the requested cap. Excess usage remains visible and cannot authorize an action.
- Preserve existing cancellation, sandbox, citation and checkout tests. Keep task permissions and final verification outside the model client.
- Exercise a third, multi-source task using only explicitly selected inputs. Require independently checkable evidence from each source.

## First increment

The shared session handles model turns for ask, teach lookups and repair. Each teach lookup has its own run. Deadlines and interruption remain task-specific. The session bounds requested completion tokens. Input tokens and wall time are separate. Multi-source execution remains pending.
