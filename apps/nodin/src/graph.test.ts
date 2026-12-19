// Run with: npm run test:ui  (Node's built-in test runner, TypeScript stripped)
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  edgeFromConnection,
  fingerprint,
  fromFlow,
  newNode,
  outputPorts,
  toFlow,
} from "./graph.ts";

const branching = {
  schemaVersion: 1,
  id: "branch",
  name: "Branch",
  settings: { timeout: 30 },
  futureField: { kept: true },
  nodes: [
    { id: "start", type: "trigger.manual", parameters: {} },
    {
      id: "check",
      type: "logic.if",
      parameters: { left: "{{input.ok}}", equals: true },
      retry: { attempts: 3, backoff: 0.5 },
      note: "extension metadata",
    },
    { id: "yes", type: "data.set", parameters: { value: "yes" } },
    { id: "no", type: "data.set", parameters: { value: "no" } },
    { id: "after", type: "data.identity", parameters: null },
  ],
  connections: [
    { from: "start", to: "check", port: "out" },
    { from: "check", to: "yes", port: "true" },
    { from: "check", to: "no", port: "false" },
    { from: "check", to: "after", port: "out" },
  ],
};

test("logic.if exposes true, false and always ports; others one output", () => {
  assert.deepEqual(outputPorts("logic.if"), ["true", "false", "out"]);
  assert.deepEqual(outputPorts("data.set"), ["out"]);
  assert.deepEqual(outputPorts("plugin.example"), ["out"]);
});

test("loading maps engine ports onto source handles and labels", () => {
  const { nodes, edges } = toFlow(branching);
  assert.equal(nodes.length, 5);
  assert.ok(nodes.every((n) => n.type === "nodin"));
  const byTarget = Object.fromEntries(edges.map((e) => [e.target, e]));
  assert.equal(byTarget.yes.sourceHandle, "true");
  assert.equal(byTarget.yes.label, "true");
  assert.equal(byTarget.no.sourceHandle, "false");
  assert.equal(byTarget.no.label, "false");
  assert.equal(byTarget.after.sourceHandle, "out");
  assert.equal(byTarget.after.label, undefined);
});

test("round trip preserves ports, retry, settings and unknown fields", () => {
  const { nodes, edges } = toFlow(branching);
  const saved = fromFlow(branching, "branch", "Branch", nodes, edges);
  assert.deepEqual(saved.connections, branching.connections);
  assert.deepEqual(saved.settings, { timeout: 30 });
  assert.deepEqual(saved.futureField, { kept: true });
  const check = saved.nodes.find((n) => n.id === "check")!;
  assert.deepEqual(check.retry, { attempts: 3, backoff: 0.5 });
  assert.equal(check.note, "extension metadata");
  assert.deepEqual(check.parameters, { left: "{{input.ok}}", equals: true });
  // Nodes without stored positions receive default positions on load; a
  // second round trip must then be stable (used as the "clean" baseline).
  assert.deepEqual(saved.nodes[1].position, { x: 300, y: 120 });
  const again = toFlow(saved);
  assert.equal(
    fingerprint(fromFlow(saved, "branch", "Branch", again.nodes, again.edges)),
    fingerprint(saved),
  );
});

test("connecting a labelled handle persists that port", () => {
  for (const port of ["true", "false", "out"]) {
    const edge = edgeFromConnection({
      source: "check",
      target: "next",
      sourceHandle: port,
      targetHandle: null,
    });
    const saved = fromFlow({}, "w", "W", [], [edge]);
    assert.deepEqual(saved.connections, [{ from: "check", to: "next", port }]);
  }
  const plain = edgeFromConnection({
    source: "a",
    target: "b",
    sourceHandle: null,
    targetHandle: null,
  });
  assert.equal(plain.data?.port, "out");
});

test("new nodes get defaults and no retry unless configured", () => {
  const node = newNode("flow.delay", 4, "n1");
  assert.deepEqual(node.data.parameters, { seconds: 1 });
  assert.deepEqual(node.position, { x: 320, y: 240 });
  const saved = fromFlow({}, "w", "W", [node], []);
  assert.equal("retry" in saved.nodes[0], false);
});

test("fingerprint ignores key order but detects edits", () => {
  const a = { ...branching, name: "Branch" };
  const reordered = JSON.parse(
    JSON.stringify({ name: "Branch", ...branching }),
  );
  assert.equal(fingerprint(a as never), fingerprint(reordered));
  assert.notEqual(
    fingerprint(a as never),
    fingerprint({ ...a, name: "Changed" } as never),
  );
});
