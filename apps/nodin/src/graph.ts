// Pure conversion between engine workflow definitions and React Flow graphs.
// No runtime imports: this module is unit-tested with `node --test`.
// The Rust engine stays authoritative: these helpers only present and carry
// data; every rule (node types, ports, cycles, limits) is enforced on save.
import type { Connection, Edge, Node } from "@xyflow/react";
import type { Workflow, WorkflowNode } from "./api";

export type Retry = { attempts: number; backoff: number };
export type NodeData = {
  [key: string]: unknown;
  kind: string;
  parameters: unknown;
  /** Original engine definition; unknown fields are preserved on save. */
  definition?: Record<string, unknown>;
  retry?: Retry;
  /** Per-node time limit in seconds (engine range 0.01–86,400). */
  timeout?: number;
  /** Status of this node in the run selected in the execution inspector. */
  runStatus?: string;
};
export type FlowNode = Node<NodeData>;

/** Settings a new workflow starts with: expression language 2 (ADR-007).
 * Existing workflows keep whatever they were saved with (default 1). */
export const NEW_WORKFLOW_SETTINGS = { expressionLanguage: 2 };

const baseKind = (kind: string) => kind.split("@")[0];

/** Output ports of a node, mirroring the engine's `registry::node_ports`:
 * conditions offer true/false/out, a switch one output per case plus its
 * fallback, a loop body/done, and every node an `error` output. The engine
 * re-checks every connection on save. */
export function outputPorts(kind: string, parameters?: unknown): string[] {
  const base = baseKind(kind);
  let ports: string[];
  if (base === "logic.if") ports = ["true", "false", "out"];
  else if (base === "flow.loop") ports = ["body", "done"];
  else if (base === "logic.switch") {
    const p = (parameters ?? {}) as { cases?: unknown; fallback?: unknown };
    const cases = Array.isArray(p.cases) ? p.cases : [];
    ports = ["out"];
    for (const c of cases) {
      const port = (c as { port?: unknown } | null)?.port;
      if (typeof port === "string" && port && !ports.includes(port))
        ports.push(port);
    }
    const fallback =
      typeof p.fallback === "string" && p.fallback ? p.fallback : "default";
    if (!ports.includes(fallback)) ports.push(fallback);
  } else ports = ["out"];
  return [...ports, "error"];
}

const PORT_LABELS: Record<string, string> = {
  true: "true",
  false: "false",
  out: "always",
  body: "each item",
  done: "done",
  error: "on error",
};

/** Text shown next to an output handle. */
export function portText(port: string): string {
  return PORT_LABELS[port] ?? port;
}

/** Label drawn on an edge (`out` edges stay unlabelled). */
export function portLabel(port: string): string | undefined {
  return port === "out" ? undefined : portText(port);
}

export function edgeFor(
  from: string,
  to: string,
  port: string,
  id?: string,
): Edge {
  return {
    id: id ?? `e-${from}-${port}-${to}`,
    source: from,
    target: to,
    sourceHandle: port,
    label: portLabel(port),
    className:
      port === "out"
        ? undefined
        : PORT_LABELS[port]
          ? `port-${port}`
          : "port-case",
    data: { port },
  };
}

/** Edge created when the user connects two handles on the canvas. */
export function edgeFromConnection(connection: Connection): Edge {
  return edgeFor(
    connection.source,
    connection.target,
    connection.sourceHandle || "out",
  );
}

const DEFAULT_PARAMETERS: Record<string, unknown> = {
  "data.set": { value: "Hello from nodin" },
  "flow.delay": { seconds: 1 },
  "logic.if@2": {
    combinator: "and",
    conditions: [{ left: "{{input.value}}", operator: "equals", right: true }],
  },
  "logic.switch": {
    value: "{{input.kind}}",
    cases: [{ port: "first", equals: "first" }],
    fallback: "default",
  },
  "flow.loop": { items: "{{input.items}}" },
  "flow.merge": { mode: "append" },
  "flow.wait": { mode: "time", seconds: 60 },
  "data.setVariable": { name: "value", value: "{{input}}" },
};

export function newNode(
  kind: string,
  index: number,
  id: string = "n_" + crypto.randomUUID(),
): FlowNode {
  return {
    id,
    type: "nodin",
    position: {
      x: 80 + (index % 3) * 240,
      y: 100 + Math.floor(index / 3) * 140,
    },
    data: { kind, parameters: DEFAULT_PARAMETERS[kind] ?? {} },
  };
}

function retryOf(n: WorkflowNode): Retry | undefined {
  const r = n.retry as Partial<Retry> | undefined;
  if (!r || typeof r !== "object") return undefined;
  return { attempts: r.attempts ?? 1, backoff: r.backoff ?? 0.2 };
}

export function toFlow(workflow: Workflow): {
  nodes: FlowNode[];
  edges: Edge[];
} {
  return {
    nodes: workflow.nodes.map((n, i) => ({
      id: n.id,
      type: "nodin",
      position: n.position || { x: 60 + i * 240, y: 120 },
      data: {
        kind: n.type,
        parameters: n.parameters,
        definition: n,
        retry: retryOf(n),
        timeout: typeof n.timeout === "number" ? n.timeout : undefined,
      },
    })),
    edges: workflow.connections.map((e, i) =>
      edgeFor(e.from, e.to, e.port || "out", `e${i}-${e.from}-${e.to}`),
    ),
  };
}

export function fromFlow(
  base: Record<string, unknown>,
  id: string,
  name: string,
  nodes: Node[],
  edges: Edge[],
): Workflow {
  return {
    ...base,
    schemaVersion: 1,
    id,
    name,
    nodes: nodes.map((n) => {
      const data = n.data as NodeData;
      const node: WorkflowNode = {
        ...(data.definition || {}),
        id: n.id,
        type: String(data.kind),
        parameters: data.parameters,
        position: n.position,
      };
      if (data.retry) node.retry = data.retry;
      if (typeof data.timeout === "number") node.timeout = data.timeout;
      else delete node.timeout;
      return node;
    }),
    connections: edges.map((e) => ({
      from: e.source,
      to: e.target,
      port: String(
        (e.data as { port?: string } | undefined)?.port ||
          e.sourceHandle ||
          "out",
      ),
    })),
  };
}

/** Stable fingerprint of a definition, used to detect unsaved edits. */
export function fingerprint(workflow: Workflow): string {
  const sort = (v: unknown): unknown =>
    Array.isArray(v)
      ? v.map(sort)
      : v && typeof v === "object"
        ? Object.fromEntries(
            Object.keys(v as object)
              .sort()
              .map((k) => [k, sort((v as Record<string, unknown>)[k])]),
          )
        : v;
  return JSON.stringify(sort(workflow));
}
