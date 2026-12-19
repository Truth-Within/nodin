# Workflow deletion policy

Deletion is available through `n3n workflow delete ID --yes` and the desktop
Delete button (with a confirmation dialog). Both call `Engine::delete_workflow`.

## What is removed

In a single SQLite `IMMEDIATE` transaction the engine removes:

- the workflow definition,
- its full version history,
- its interval schedule, if any,
- every folder, HTTP and credential grant for the workflow.

Stored OS credentials themselves are not deleted; only this workflow's
permission to use them is revoked. If any statement fails, the transaction
rolls back and nothing is removed.

## What is kept

**Execution history is retained.** Each run already stores an immutable
snapshot of the definition it executed, so runs of a deleted workflow stay
inspectable with `n3n runs get` and in the desktop Executions tab. No existing
data model or documented policy requires deleting them, so the engine does not.

A retained failed, timed-out or interrupted run can still be resumed from its
snapshot after review. Because the grants are gone, any file, HTTP or
credential step will be refused unless matching access is granted again.
Re-creating a workflow with the same id does not restore the old grants.

## When deletion is refused

- The workflow does not exist (`Workflow not found`).
- One of its executions is waiting for approval. Approve or cancel it first.
- One of its executions is running right now, detected through the per-run
  operating-system lock that live executions hold. Wait for it to finish or
  cancel it. Interrupted runs whose process has exited do not block deletion.

The CLI also refuses without `--yes`, describing what would be removed.

## Result

The engine returns:

```json
{"id":"…","deleted":true,"versionsRemoved":3,"scheduleRemoved":false,
 "grantsRevoked":{"files":1,"http":1,"credentials":0},"runsRetained":5}
```

Tests: `crates/nodin-core/tests/workflows.rs` (cleanup, unknown id, forced
failure rollback, approval and live-run refusal, resume after deletion) and the
CLI confirmation test in `crates/n3n/tests/cli.rs`.
