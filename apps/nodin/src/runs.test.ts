import { test } from "node:test";
import assert from "node:assert/strict";
import {
  formatDuration,
  runActions,
  waitIsEarly,
  waitSummary,
  runNodeRows,
  runNodeStatuses,
} from "./runs.ts";
import type { Run } from "./api.ts";

const run: Run = {
  id: "r1",
  workflow_id: "wf",
  status: "waiting_approval",
  waitingNode: "gate",
  created: 100,
  finished: 101.5,
  workflow: {
    name: "Demo",
    nodes: [
      { id: "a", type: "trigger.manual" },
      { id: "gate", type: "flow.approval" },
      { id: "c", type: "data.set" },
    ],
  },
  nodes: { a: { status: "succeeded", attempts: 1, output: 1 } },
};

test("actions follow run status", () => {
  assert.deepEqual(runActions("waiting_approval"), {
    resume: false,
    cancel: true,
    approve: true,
    resumeWait: false,
  });
  assert.deepEqual(runActions("failed"), {
    resume: true,
    cancel: false,
    approve: false,
    resumeWait: false,
  });
  assert.deepEqual(runActions("succeeded"), {
    resume: false,
    cancel: false,
    approve: false,
    resumeWait: false,
  });
});

test("canvas statuses only apply to the edited workflow", () => {
  assert.deepEqual(runNodeStatuses(run, "other"), {});
  assert.deepEqual(runNodeStatuses(null, "wf"), {});
  assert.deepEqual(runNodeStatuses(run, "wf"), {
    a: "succeeded",
    gate: "waiting_approval",
  });
});

test("node rows keep workflow order and mark unstarted nodes", () => {
  const rows = runNodeRows(run);
  assert.deepEqual(
    rows.map((r) => [r.id, r.kind, r.status]),
    [
      ["a", "trigger.manual", "succeeded"],
      ["gate", "flow.approval", "waiting_approval"],
      ["c", "data.set", "not_started"],
    ],
  );
});

test("helpers do not modify the stored record", () => {
  const before = JSON.stringify(run);
  runNodeRows(run);
  runNodeStatuses(run, "wf");
  formatDuration(run);
  assert.equal(JSON.stringify(run), before);
});

test("duration formatting", () => {
  assert.equal(formatDuration(run), "1.5 s");
  assert.equal(formatDuration({ ...run, finished: undefined }), "");
  assert.equal(formatDuration({ ...run, finished: 100.25 }), "250 ms");
});

test("waiting runs offer resume-wait and cancel, and say what they wait for", () => {
  assert.deepEqual(runActions("waiting_timer"), {
    resume: false,
    cancel: true,
    approve: false,
    resumeWait: true,
  });
  assert.equal(runActions("waiting_event").resumeWait, true);
  const timer: Run = {
    id: "r2",
    workflow_id: "wf",
    status: "waiting_timer",
    wait: {
      id: "w1",
      mode: "time",
      node: "pause",
      path: "/nodes/pause",
      dueAt: 200,
    },
    nodes: { pause: { status: "waiting" } },
  };
  assert.equal(waitIsEarly(timer, 100), true);
  assert.equal(waitIsEarly(timer, 300), false);
  assert.ok(waitSummary(timer, 100).startsWith("timer at pause, due "));
  assert.ok(waitSummary(timer, 300).includes("due since"));
  assert.equal(runNodeStatuses(timer, "wf").pause, "waiting");
  const nested: Run = {
    ...timer,
    status: "waiting_event",
    wait: {
      id: "w2",
      mode: "event",
      node: "hold",
      event: "go",
      path: "/nodes/call/child/nodes/hold",
    },
    nodes: { call: { status: "running" } },
  };
  assert.equal(waitSummary(nested), 'event "go" at hold');
  assert.equal(waitIsEarly(nested), false);
  // A wait inside a sub-workflow shows on the calling node.
  assert.equal(runNodeStatuses(nested, "wf").call, "waiting");
  assert.equal(waitSummary({ ...timer, status: "succeeded" }), "");
});
