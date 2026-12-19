import { useCallback, useEffect, useMemo, useState } from "react";
import {
  addEdge,
  useNodesState,
  useEdgesState,
  Connection,
  Node,
  Edge,
} from "@xyflow/react";
import {
  rpc,
  confirmed,
  isCancelled,
  reportUnsaved,
  CredentialGrant,
  FileGrant,
  HttpGrant,
  PluginSummary,
  Run,
  Workflow,
  WorkflowSummary,
} from "./api";
import { Toolbar } from "./components/Toolbar";
import { Sidebar } from "./components/Sidebar";
import { WorkflowCanvas } from "./components/WorkflowCanvas";
import { NodeInspector } from "./components/NodeInspector";
import { JsonSchema } from "./components/SchemaForm";
import { CredentialsPanel } from "./components/CredentialsPanel";
import { HttpPermissionsPanel } from "./components/HttpPermissionsPanel";
import { FolderPermissionsPanel } from "./components/FolderPermissionsPanel";
import { ExecutionPanel } from "./components/ExecutionPanel";
import { EditorActions } from "./components/types";
import { WorkflowSettings } from "./components/WorkflowSettings";
import { ConfirmDialog, ConfirmRequest } from "./components/ConfirmDialog";
import { InspectorTabs, TabId } from "./components/InspectorTabs";
import { runNodeStatuses } from "./runs";
import {
  edgeFromConnection,
  fingerprint,
  FlowNode,
  fromFlow,
  newNode,
  NEW_WORKFLOW_SETTINGS,
  Retry,
  toFlow,
} from "./graph";

const INVALID = "Workflow is not valid";
// Save stops early on an engine validation error that is already shown.
const isInvalid = (e: unknown) => e instanceof Error && e.message === INVALID;

export function App() {
  const [nodes, setNodes, onNodesChange] = useNodesState<Node>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  const [definitionBase, setDefinitionBase] = useState<Record<string, unknown>>(
    {},
  );
  const [id, setId] = useState("");
  const [name, setName] = useState("Untitled workflow");
  const [workflows, setWorkflows] = useState<WorkflowSummary[]>([]);
  const [library, setLibrary] = useState<string[]>([]);
  const [schemas, setSchemas] = useState<Record<string, JsonSchema>>({});
  const [credentials, setCredentials] = useState<{ id: string }[]>([]);
  const [credentialGrants, setCredentialGrants] = useState<CredentialGrant[]>(
    [],
  );
  const [httpGrants, setHttpGrants] = useState<HttpGrant[]>([]);
  const [fileGrants, setFileGrants] = useState<FileGrant[]>([]);
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [message, setMessage] = useState("Ready");
  const [runs, setRuns] = useState<Run[]>([]);
  const [busy, setBusy] = useState(false);
  const [light, setLight] = useState(false);
  // Fingerprint of the last loaded or saved definition (unsaved-change check).
  const [baseline, setBaseline] = useState(() =>
    fingerprint(fromFlow({}, "", "Untitled workflow", [], [])),
  );
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabId>("editor");
  const [inspected, setInspected] = useState<Run | null>(null);
  const report = (e: unknown) => setMessage(String(e));
  const refresh = async () => {
    setWorkflows(await rpc("list"));
    setRuns(await rpc("runs"));
    setLibrary(await rpc("integrations"));
    const catalog =
      await rpc<
        { type: string; id: string; version: number; parameters: JsonSchema }[]
      >("node_catalog");
    // Version 1 under its bare name (as in the library), later versions by id.
    setSchemas(
      Object.fromEntries(
        catalog.map((d) => [
          d.version === 1 || !d.id ? d.type : d.id,
          d.parameters,
        ]),
      ),
    );
    setPlugins(await rpc("plugins"));
    setFileGrants(await rpc("file_grants"));
    setHttpGrants(await rpc("http_grants"));
    setCredentials(await rpc("credentials"));
    setCredentialGrants(await rpc("credential_grants"));
  };
  useEffect(() => {
    refresh().catch(report);
  }, []);
  const connect = useCallback(
    (c: Connection) => setEdges((e) => addEdge(edgeFromConnection(c), e)),
    [setEdges],
  );
  function resetEditor(message: string) {
    const wid = "wf_" + crypto.randomUUID();
    const base = { settings: { ...NEW_WORKFLOW_SETTINGS } };
    setDefinitionBase(base);
    setId(wid);
    setName("Untitled workflow");
    setNodes([]);
    setEdges([]);
    setSelected(null);
    setValidationError(null);
    setBaseline(fingerprint(fromFlow(base, wid, "Untitled workflow", [], [])));
    setMessage(message);
  }
  function newWorkflow() {
    resetEditor("Add a node to begin");
  }
  async function load(wid: string) {
    const w = await rpc<Workflow>("get", { id: wid });
    setDefinitionBase(w);
    setId(w.id);
    setName(w.name);
    const flow = toFlow(w);
    setNodes(flow.nodes);
    setEdges(flow.edges);
    setSelected(null);
    setValidationError(null);
    setBaseline(fingerprint(fromFlow(w, w.id, w.name, flow.nodes, flow.edges)));
  }
  /** Run an action that replaces the editor, asking first if edits are unsaved. */
  function guard(what: string, action: () => void | Promise<void>) {
    if (!dirty) {
      Promise.resolve(action()).catch(report);
      return;
    }
    setConfirm({
      title: "Discard unsaved changes?",
      body: `"${name}" has changes that are not saved. ${what} will discard them.`,
      confirmLabel: "Discard changes",
      cancelLabel: "Keep editing",
      danger: true,
      onConfirm: () => Promise.resolve(action()).catch(report),
    });
  }
  function add(kind: string) {
    if (!id) setId("wf_" + crypto.randomUUID());
    setNodes((ns) => [...ns, newNode(kind, ns.length)]);
  }
  function definition(): Workflow {
    return fromFlow(definitionBase, id, name, nodes, edges);
  }
  /** Ask the engine to validate; it stays the only authority on the rules. */
  async function validate(): Promise<boolean> {
    try {
      const result = await rpc<{ order: string[] }>("validate", definition());
      setValidationError(null);
      setMessage(
        `Workflow is valid: ${result.order.length} node${result.order.length === 1 ? "" : "s"} in execution order`,
      );
      return true;
    } catch (e) {
      setValidationError(String(e));
      setMessage("Not saved: the workflow is not valid");
      return false;
    }
  }
  async function save() {
    const current = definition();
    if (!(await validate())) throw new Error(INVALID);
    const result = await rpc<{ version: number }>("save", current);
    setBaseline(fingerprint(current));
    setMessage("Saved version " + result.version);
    await refresh();
  }
  /** Deletion is confirmed in a native dialog owned by Rust (ADR-006). */
  async function requestDelete() {
    const target = { id, name };
    try {
      const r = await confirmed.deleteWorkflow<{
        versionsRemoved: number;
        grantsRevoked: { files: number; http: number; credentials: number };
        runsRetained: number;
      }>(target.id);
      if (isCancelled(r)) {
        setMessage(`"${target.name}" was not deleted`);
        return;
      }
      const g = r.grantsRevoked;
      resetEditor(
        `Deleted "${target.name}": ${r.versionsRemoved} version(s) removed; grants revoked (folders ${g.files}, HTTP ${g.http}, credentials ${g.credentials}); ${r.runsRetained} execution(s) kept`,
      );
      await refresh();
    } catch (e) {
      report(e);
    }
  }
  /**
   * Ask before the Delete/Backspace key removes nodes that still have
   * connections; deleting loose nodes or single connections needs no prompt.
   */
  function confirmCanvasDelete({
    nodes: doomed,
  }: {
    nodes: Node[];
    edges: Edge[];
  }): Promise<boolean> {
    const ids = new Set(doomed.map((n) => n.id));
    const linked = edges.filter((e) => ids.has(e.source) || ids.has(e.target));
    if (doomed.length === 0 || linked.length === 0)
      return Promise.resolve(true);
    return new Promise((resolve) =>
      setConfirm({
        title:
          doomed.length === 1
            ? `Delete node "${doomed[0].id}"?`
            : `Delete ${doomed.length} nodes?`,
        body: `This also removes ${linked.length} connection${linked.length === 1 ? "" : "s"}. Unsaved deletions can be undone by reopening the workflow without saving.`,
        confirmLabel: "Delete",
        danger: true,
        onConfirm: () => resolve(true),
        onCancel: () => resolve(false),
      }),
    );
  }
  async function execute() {
    setBusy(true);
    try {
      await save();
      const result = await rpc<Run>("run", { id, input: null });
      setMessage("Execution " + result.status);
      // Show the new run's node statuses on the canvas.
      if (result.id) setInspected(result);
      await refresh();
    } catch (e) {
      if (!isInvalid(e)) report(e);
    } finally {
      setBusy(false);
    }
  }
  function updateSelected(
    change: (data: FlowNode["data"]) => FlowNode["data"],
  ) {
    setNodes((ns) =>
      ns.map((n) =>
        n.id === selected
          ? { ...n, data: change(n.data as FlowNode["data"]) }
          : n,
      ),
    );
  }
  const settings = (definitionBase.settings as Record<string, unknown>) || {};
  const dirty = fingerprint(definition()) !== baseline;
  // The native close and quit guard asks before unsaved edits are lost.
  useEffect(() => {
    reportUnsaved(dirty, name);
  }, [dirty, name]);
  // Live refresh: poll execution history while any execution is active.
  const active = runs.some(
    (r) => r.status === "running" || r.status === "waiting_approval",
  );
  useEffect(() => {
    if (!active && !busy) return;
    const timer = setInterval(() => {
      rpc<Run[]>("runs")
        .then((latest) => {
          setRuns(latest);
          setInspected((current) =>
            current
              ? (latest.find((r) => r.id === current.id) ?? current)
              : current,
          );
        })
        .catch(() => {});
    }, 1000);
    return () => clearInterval(timer);
  }, [active, busy]);
  const saved = workflows.some((w) => w.id === id);
  const statuses = runNodeStatuses(inspected, id);
  // Display-only copies: run statuses never enter the edited definition.
  const displayNodes = useMemo(
    () =>
      Object.keys(statuses).length === 0
        ? nodes
        : nodes.map((n) =>
            statuses[n.id]
              ? { ...n, data: { ...n.data, runStatus: statuses[n.id] } }
              : n,
          ),
    [nodes, JSON.stringify(statuses)],
  );
  const actions: EditorActions = {
    workflowId: id,
    busy,
    setBusy,
    save,
    refresh,
    notify: setMessage,
    report,
  };
  return (
    <div className={light ? "app light" : "app"}>
      <Toolbar
        name={name}
        onNameChange={setName}
        onNew={() => guard("Starting a new workflow", newWorkflow)}
        onSave={() =>
          save().catch((e) => {
            if (!isInvalid(e)) report(e);
          })
        }
        onValidate={() => validate()}
        onRun={execute}
        onDelete={requestDelete}
        canDelete={saved}
        dirty={dirty}
        onToggleTheme={() => setLight(!light)}
        busy={busy}
      />
      {validationError && (
        <div className="banner error" role="alert">
          <span>
            <strong className="banner-title">Workflow is not valid.</strong>{" "}
            {validationError.replace(/^Error: /, "")}
          </span>
          <button onClick={() => setValidationError(null)}>Dismiss</button>
        </div>
      )}
      <main>
        <Sidebar
          workflowId={id}
          workflows={workflows}
          onOpen={(wid) => {
            if (!wid || wid === id) return;
            guard("Opening another workflow", () => load(wid));
          }}
          library={library}
          onAdd={add}
          plugins={plugins}
          refresh={refresh}
          notify={setMessage}
          report={report}
        />
        <WorkflowCanvas
          nodes={displayNodes}
          edges={edges}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onConnect={connect}
          onBeforeDelete={confirmCanvasDelete}
          onSelectNode={(n) => setSelected(n.id)}
          onDropKind={(kind) => {
            if (library.includes(kind)) add(kind);
          }}
          light={light}
        />
        <aside className="inspector">
          <InspectorTabs tab={tab} onChange={setTab}>
            {{
              editor: (
                <>
                  <WorkflowSettings
                    settings={settings}
                    onChange={(next) =>
                      setDefinitionBase({ ...definitionBase, settings: next })
                    }
                  />
                  <NodeInspector
                    schemas={schemas}
                    node={
                      nodes.find((n) => n.id === selected) as
                        FlowNode | undefined
                    }
                    credentials={credentials}
                    onParametersChange={(parameters) =>
                      updateSelected((d) => ({ ...d, parameters }))
                    }
                    onRetryChange={(retry: Retry) =>
                      updateSelected((d) => ({ ...d, retry }))
                    }
                    onTimeoutChange={(timeout) =>
                      updateSelected((d) => ({ ...d, timeout }))
                    }
                    language={
                      typeof settings.expressionLanguage === "number"
                        ? settings.expressionLanguage
                        : 1
                    }
                    workflows={workflows.filter((w) => w.id !== id)}
                    notify={setMessage}
                  />
                </>
              ),
              runs: (
                <>
                  <h2>Execution history</h2>
                  <ExecutionPanel
                    actions={actions}
                    runs={runs}
                    inspectedId={inspected?.id ?? null}
                    onInspect={setInspected}
                  />
                </>
              ),
              access: (
                <>
                  <CredentialsPanel
                    actions={actions}
                    credentials={credentials}
                    grants={credentialGrants}
                  />
                  <HttpPermissionsPanel actions={actions} grants={httpGrants} />
                  <FolderPermissionsPanel
                    actions={actions}
                    grants={fileGrants}
                  />
                </>
              ),
            }}
          </InspectorTabs>
        </aside>
      </main>
      <footer role="status">{message}</footer>
      <ConfirmDialog request={confirm} onClose={() => setConfirm(null)} />
    </div>
  );
}
