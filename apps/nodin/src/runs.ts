// Pure helpers for presenting stored execution records. They only read the
// record the engine returned; the engine decides what each action may do.
import type { Run } from "./api";

export type RunActions = { resume: boolean; cancel: boolean; approve: boolean };

/** Which controls to offer for a run, mirroring the existing panel's rules. */
export function runActions(status: string): RunActions {
  return {
    resume: ["running", "failed", "timed_out"].includes(status),
    cancel: ["running", "waiting_approval"].includes(status),
    approve: status === "waiting_approval",
  };
}

/**
 * Per-node statuses to draw on the canvas, only when the run belongs to the
 * workflow being edited. A waiting approval node is shown as waiting.
 */
export function runNodeStatuses(
  run: Run | null | undefined,
  workflowId: string,
): Record<string, string> {
  if (!run || !workflowId || run.workflow_id !== workflowId) return {};
  const statuses: Record<string, string> = {};
  for (const [id, node] of Object.entries(run.nodes || {}))
    statuses[id] = node.status;
  if (run.status === "waiting_approval" && run.waitingNode)
    statuses[run.waitingNode] = "waiting_approval";
  return statuses;
}

/** Human readable duration in seconds, or "" when not finished. */
export function formatDuration(run: Run): string {
  if (run.created === undefined || run.finished === undefined) return "";
  const s = Math.max(0, run.finished - run.created);
  if (s < 1) return `${Math.round(s * 1000)} ms`;
  if (s < 120) return `${s.toFixed(1)} s`;
  return `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}

export function formatTime(seconds?: number): string {
  if (seconds === undefined) return "";
  return new Date(seconds * 1000).toLocaleString();
}

/** Display rows for a run's nodes in workflow order, then any extras. */
export function runNodeRows(run: Run) {
  const recorded = run.nodes || {};
  const order = (run.workflow?.nodes || []).map((n) => ({
    id: n.id,
    kind: n.type,
  }));
  const known = new Set(order.map((n) => n.id));
  for (const id of Object.keys(recorded))
    if (!known.has(id)) order.push({ id, kind: "" });
  return order.map(({ id, kind }) => ({
    id,
    kind,
    status:
      recorded[id]?.status ??
      (run.waitingNode === id ? "waiting_approval" : "not_started"),
    attempts: recorded[id]?.attempts,
    error: recorded[id]?.error,
    output: recorded[id]?.output,
  }));
}

export function runLabel(run: Run): string {
  return run.workflow?.name || run.workflow_id;
}
