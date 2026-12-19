import { test } from "node:test";
import assert from "node:assert/strict";
import {
  formatDuration,
  runActions,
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
  });
  assert.deepEqual(runActions("failed"), {
    resume: true,
    cancel: false,
    approve: false,
  });
  assert.deepEqual(runActions("succeeded"), {
    resume: false,
    cancel: false,
    approve: false,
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
