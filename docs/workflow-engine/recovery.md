# Reviewed execution recovery

`n3n runs get RUN_ID` inspects a saved run. After reviewing external effects, use:

```sh
n3n runs resume RUN_ID --acknowledge-side-effects
```

The desktop Resume button opens a review panel containing the run record and a separate confirmation button. Only failed, timed-out or interrupted running records can resume. A live execution holds a per-run operating-system file lock, so another CLI or desktop cannot concurrently recover it. Locks are released by the OS when a process exits. Cancelled executions remain cancelled, successful executions cannot resume, and waiting approvals use the approval operation.

Recovery uses the original saved workflow, inputs, resolved plugin definitions and approval history. Successfully checkpointed nodes and skipped branches stay completed. Unfinished nodes run again with a fresh retry budget and the workflow's configured timeout. Each recovery records its prior status and node attempt/error metadata; at most 20 recoveries are allowed per run. Current local permission grants are still enforced.

This is explicit local recovery, not automatic replay or exactly-once delivery. A crash after an external operation but before its success checkpoint can leave an uncertain effect. Review the destination before retrying. The engine cannot undo external operations, and operations such as exclusive file creation may require manual reconciliation. File-lock behavior assumes a local filesystem; shared network storage and distributed recovery are unsupported. Do not remove run-lock files while any client may be running. Older application versions do not acquire these locks: stop them before using recovery in the new version.

Tests cover live-client exclusion, immutable snapshots, completed-file preservation, cancellation refusal, and an actual CLI child terminated during a checkpointed delay then recovered by another CLI process. Native desktop review/confirmation receives a separate smoke test. General job leases, remote workers and automatic crash replay remain unimplemented.
