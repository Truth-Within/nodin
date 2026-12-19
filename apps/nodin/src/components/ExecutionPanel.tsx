import { useEffect, useState } from "react";
import { rpc, Run } from "../api";
import {
  formatDuration,
  formatTime,
  runActions,
  runLabel,
  runNodeRows,
  waitIsEarly,
  waitSummary,
} from "../runs";
import { EditorActions } from "./types";

type Props = {
  actions: EditorActions;
  runs: Run[];
  /** Run currently inspected (its id), shared with the canvas overlay. */
  inspectedId: string | null;
  onInspect: (run: Run | null) => void;
};

const show = (value: unknown) =>
  typeof value === "string" ? value : JSON.stringify(value, null, 2);

export function ExecutionPanel({
  actions,
  runs,
  inspectedId,
  onInspect,
}: Props) {
  const { busy, setBusy, refresh, notify, report, workflowId } = actions;
  const [pendingResume, setPendingResume] = useState<Run | null>(null);
  const [pendingWait, setPendingWait] = useState<Run | null>(null);
  const [waitPayload, setWaitPayload] = useState("");
  const [onlyCurrent, setOnlyCurrent] = useState(false);
  const [detail, setDetail] = useState<Run | null>(null);

  // Read-only: fetch the stored record again whenever history refreshes, so
  // the details follow a live run. Nothing here writes to the engine.
  useEffect(() => {
    if (!inspectedId) {
      setDetail(null);
      return;
    }
    let live = true;
    rpc<Run>("run_get", { id: inspectedId })
      .then((r) => {
        if (!live) return;
        setDetail(r);
        onInspect(r);
      })
      .catch((e) => {
        if (!live) return;
        setDetail(null);
        onInspect(null);
        report(e);
      });
    return () => {
      live = false;
    };
  }, [inspectedId, runs]);

  async function approve(r: Run) {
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
  }
  async function resumeWait(r: Run) {
    let payload: unknown = undefined;
    if (waitPayload.trim()) {
      try {
        payload = JSON.parse(waitPayload);
      } catch (e) {
        report(
          new Error(
            "The wait was not resumed: the payload is not valid JSON (" +
              (e instanceof Error ? e.message : String(e)) +
              ")",
          ),
        );
        return;
      }
    }
    setBusy(true);
    try {
      const result = await rpc<Run>("resume_wait", {
        id: r.id,
        waitId: r.wait?.id,
        payload,
        early: waitIsEarly(r),
      });
      notify("Execution " + result.status.replace("_", " "));
      setPendingWait(null);
      setWaitPayload("");
      await refresh();
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  async function cancel(r: Run) {
    try {
      await rpc("cancel", { id: r.id });
      notify("Cancellation requested");
      await refresh();
    } catch (e) {
      report(e);
    }
  }

  const visible = runs.filter(
    (r) => !onlyCurrent || r.workflow_id === workflowId,
  );
  const detailActions = detail ? runActions(detail.status) : null;

  return (
    <>
      {pendingWait && (
        <section role="dialog" aria-label="Resume waiting execution">
          <h3>
            {waitIsEarly(pendingWait)
              ? "Resume before the timer is due?"
              : "Resume the wait"}
          </h3>
          <p>
            {pendingWait.workflow_id} ({pendingWait.id.slice(0, 8)}) is waiting
            for {waitSummary(pendingWait)}.{" "}
            {waitIsEarly(pendingWait)
              ? "Resuming now skips the rest of the wait."
              : "The run continues from the wait node."}
          </p>
          <label>
            Payload (JSON, optional; becomes the wait node’s output)
            <textarea
              aria-label="Wait payload JSON"
              value={waitPayload}
              placeholder={
                pendingWait.wait?.mode === "event"
                  ? '{"status": "paid"}'
                  : "Empty passes the wait’s input on"
              }
              onChange={(e) => setWaitPayload(e.target.value)}
            />
          </label>
          <div className="run-actions">
            <button
              className="primary"
              disabled={busy}
              onClick={() => resumeWait(pendingWait)}
            >
              {waitIsEarly(pendingWait) ? "Resume early" : "Resume wait"}
            </button>
            <button disabled={busy} onClick={() => setPendingWait(null)}>
              Keep waiting
            </button>
          </div>
        </section>
      )}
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
      <div className="run-toolbar">
        <button onClick={() => refresh().catch(report)}>Refresh</button>
        <label className="check">
          <input
            type="checkbox"
            checked={onlyCurrent}
            onChange={(e) => setOnlyCurrent(e.target.checked)}
          />
          This workflow only
        </label>
      </div>
      <div className="run-actions">
        {runs
          .filter((r) => runActions(r.status).resume)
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
          .filter((r) => runActions(r.status).cancel)
          .map((r) => (
            <button key={"cancel-" + r.id} onClick={() => cancel(r)}>
              Cancel {r.workflow_id} ({r.id.slice(0, 8)})
            </button>
          ))}
        {runs
          .filter((r) => runActions(r.status).approve)
          .map((r) => (
            <button key={r.id} disabled={busy} onClick={() => approve(r)}>
              Approve and resume {r.workflow_id} ({r.id.slice(0, 8)})
            </button>
          ))}
      </div>
      {visible.length === 0 ? (
        <p className="muted">No executions recorded yet.</p>
      ) : (
        <ul className="run-list" aria-label="Execution history">
          {visible.map((r) => (
            <li key={r.id}>
              <button
                className={
                  "run-item status-" +
                  r.status +
                  (r.id === inspectedId ? " active" : "")
                }
                aria-pressed={r.id === inspectedId}
                data-run-id={r.id}
                onClick={() =>
                  r.id === inspectedId ? onInspect(null) : onInspect(r)
                }
              >
                <span className="run-status">{r.status.replace("_", " ")}</span>
                <span className="run-name">{runLabel(r)}</span>
                <span className="run-time">{formatTime(r.created)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {detail && (
        <section
          className="run-detail"
          aria-label="Execution details"
          data-run-id={detail.id}
        >
          <h3>
            {runLabel(detail)}{" "}
            <span className={"badge status-" + detail.status}>
              {detail.status.replace("_", " ")}
            </span>
          </h3>
          <dl>
            <dt>Execution</dt>
            <dd>{detail.id}</dd>
            <dt>Started</dt>
            <dd>{formatTime(detail.created)}</dd>
            {detail.finished !== undefined && (
              <>
                <dt>Finished</dt>
                <dd>
                  {formatTime(detail.finished)} ({formatDuration(detail)})
                </dd>
              </>
            )}
            {detail.waitingNode && (
              <>
                <dt>Waiting at</dt>
                <dd>
                  {detail.waitingNode}
                  {detail.waitingScope ? ` (${detail.waitingScope})` : ""}
                </dd>
              </>
            )}
            {waitSummary(detail) && (
              <>
                <dt>Waiting for</dt>
                <dd data-testid="wait-summary">{waitSummary(detail)}</dd>
              </>
            )}
            {!!detail.recoveries?.length && (
              <>
                <dt>Recoveries</dt>
                <dd>{detail.recoveries.length}</dd>
              </>
            )}
          </dl>
          {detail.error && (
            <p className="error-text" role="note">
              {detail.error}
            </p>
          )}
          {detail.workflow_id !== workflowId && (
            <p className="muted">
              This execution belongs to another workflow, so the canvas is not
              highlighted.
            </p>
          )}
          <p className="muted">
            Read-only view of the stored record and the workflow snapshot it
            ran; inspecting it never changes the workflow.
          </p>
          <table className="run-nodes">
            <thead>
              <tr>
                <th scope="col">Node</th>
                <th scope="col">Status</th>
                <th scope="col">Tries</th>
              </tr>
            </thead>
            <tbody>
              {runNodeRows(detail).map((row) => (
                <tr key={row.id} data-node-id={row.id}>
                  <td>
                    <span className="run-node-kind">{row.kind}</span>
                    <span className="run-node-id">{row.id}</span>
                    {row.error && (
                      <span className="error-text">{row.error}</span>
                    )}
                    {row.output !== undefined && (
                      <details>
                        <summary>Output</summary>
                        <pre>{show(row.output)}</pre>
                      </details>
                    )}
                  </td>
                  <td>
                    <span className={"badge status-" + row.status}>
                      {row.status.replace("_", " ")}
                    </span>
                  </td>
                  <td>{row.attempts ?? ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {detailActions &&
            (detailActions.approve ||
              detailActions.cancel ||
              detailActions.resumeWait ||
              detailActions.resume) && (
              <div className="run-actions">
                {detailActions.approve && (
                  <button
                    className="primary"
                    disabled={busy}
                    onClick={() => approve(detail)}
                  >
                    Approve selected execution
                  </button>
                )}
                {detailActions.resumeWait && (
                  <button
                    className="primary"
                    disabled={busy}
                    onClick={() => {
                      setWaitPayload("");
                      setPendingWait(detail);
                    }}
                  >
                    Resume wait
                  </button>
                )}
                {detailActions.resume && (
                  <button
                    disabled={busy}
                    onClick={() => setPendingResume(detail)}
                  >
                    Review and resume selected execution
                  </button>
                )}
                {detailActions.cancel && (
                  <button onClick={() => cancel(detail)}>
                    Cancel selected execution
                  </button>
                )}
              </div>
            )}
        </section>
      )}
    </>
  );
}
