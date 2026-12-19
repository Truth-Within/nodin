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
  /** Status of this node in the run selected in the execution inspector. */
  runStatus?: string;
};
export type FlowNode = Node<NodeData>;

/** Output ports the canvas offers. The engine accepts `true`/`false` only from
 * `logic.if`; `out` from `logic.if` always passes its result downstream. */
export function outputPorts(kind: string): string[] {
  return kind === "logic.if" ? ["true", "false", "out"] : ["out"];
}

export function portLabel(port: string): string | undefined {
  if (port === "true") return "true";
  if (port === "false") return "false";
  return undefined;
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
    className: port === "out" ? undefined : `port-${port}`,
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
