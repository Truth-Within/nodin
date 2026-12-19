import { useState } from "react";
import { rpc, Run } from "../api";
import { EditorActions } from "./types";

export function ExecutionPanel({
  actions,
  runs,
}: {
  actions: EditorActions;
  runs: Run[];
}) {
  const { busy, setBusy, refresh, notify, report } = actions;
  const [pendingResume, setPendingResume] = useState<Run | null>(null);
  return (
    <>
      {pendingResume && (
        <section role="dialog" aria-label="Review execution recovery">
          <h3>Review before resuming</h3>
          <p>
            An interrupted operation may already have changed files or remote
            data. Completed steps stay completed; unfinished steps may repeat
            effects. Active executions cannot resume.
          </p>
          <pre>{JSON.stringify(pendingResume, null, 2)}</pre>
          <button
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                const result = await rpc<{ status: string }>("resume", {
                  id: pendingResume.id,
                  acknowledgeSideEffects: true,
                });
                await refresh();
                notify("Resumed execution " + result.status);
                setPendingResume(null);
              } catch (e) {
                report(e);
              } finally {
                setBusy(false);
              }
            }}
          >
            Resume reviewed execution
          </button>
          <button disabled={busy} onClick={() => setPendingResume(null)}>
            Keep execution stopped
          </button>
        </section>
      )}
      <button onClick={() => refresh().catch(report)}>Refresh</button>
      {runs
        .filter((r) => ["running", "failed", "timed_out"].includes(r.status))
        .map((r) => (
          <button
            key={"resume-" + r.id}
            disabled={busy}
            onClick={() => setPendingResume(r)}
          >
            Resume {r.workflow_id} ({r.id.slice(0, 8)})
          </button>
        ))}
      {runs
        .filter((r) => ["running", "waiting_approval"].includes(r.status))
        .map((r) => (
          <button
            key={"cancel-" + r.id}
            onClick={async () => {
              try {
                await rpc("cancel", { id: r.id });
                notify("Cancellation requested");
                await refresh();
              } catch (e) {
                report(e);
              }
            }}
          >
            Cancel {r.workflow_id} ({r.id.slice(0, 8)})
          </button>
        ))}
      {runs
        .filter((r) => r.status === "waiting_approval")
        .map((r) => (
          <button
            key={r.id}
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                const result = await rpc<Run>("approve", { id: r.id });
                notify("Execution " + result.status);
                await refresh();
              } catch (e) {
                report(e);
              } finally {
                setBusy(false);
              }
            }}
          >
            Approve and resume {r.workflow_id} ({r.id.slice(0, 8)})
          </button>
        ))}
      <pre>{JSON.stringify(runs.slice(0, 5), null, 2)}</pre>
    </>
  );
}
