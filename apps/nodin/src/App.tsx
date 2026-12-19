import { useCallback, useEffect, useState } from "react";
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
import { CredentialsPanel } from "./components/CredentialsPanel";
import { HttpPermissionsPanel } from "./components/HttpPermissionsPanel";
import { FolderPermissionsPanel } from "./components/FolderPermissionsPanel";
import { ExecutionPanel } from "./components/ExecutionPanel";
import { EditorActions } from "./components/types";
import { WorkflowSettings } from "./components/WorkflowSettings";
import {
  edgeFromConnection,
  FlowNode,
  fromFlow,
  newNode,
  Retry,
  toFlow,
} from "./graph";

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
  const report = (e: unknown) => setMessage(String(e));
  const refresh = async () => {
    setWorkflows(await rpc("list"));
    setRuns(await rpc("runs"));
    setLibrary(await rpc("integrations"));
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
  function newWorkflow() {
    setDefinitionBase({});
    setId("wf_" + crypto.randomUUID());
    setName("Untitled workflow");
    setNodes([]);
    setEdges([]);
    setSelected(null);
    setMessage("Add a node to begin");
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
  }
  function add(kind: string) {
    if (!id) setId("wf_" + crypto.randomUUID());
    setNodes((ns) => [...ns, newNode(kind, ns.length)]);
  }
  function definition(): Workflow {
    return fromFlow(definitionBase, id, name, nodes, edges);
  }
  async function save() {
    const result = await rpc<{ version: number }>("save", definition());
    setMessage("Saved version " + result.version);
    await refresh();
  }
  async function execute() {
    setBusy(true);
    try {
      await save();
      const result = await rpc<{ status: string }>("run", { id, input: null });
      setMessage("Execution " + result.status);
      await refresh();
    } catch (e) {
      report(e);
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
        onNew={newWorkflow}
        onSave={() => save().catch(report)}
        onRun={execute}
        onToggleTheme={() => setLight(!light)}
        busy={busy}
      />
      <main>
        <Sidebar
          workflowId={id}
          workflows={workflows}
          onOpen={(wid) => load(wid).catch(report)}
          library={library}
          onAdd={add}
          plugins={plugins}
          refresh={refresh}
          notify={setMessage}
          report={report}
        />
        <WorkflowCanvas
          nodes={nodes}
          edges={edges}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onConnect={connect}
          onSelectNode={(n) => setSelected(n.id)}
          onDropKind={(kind) => {
            if (library.includes(kind)) add(kind);
          }}
          light={light}
        />
        <aside className="inspector">
          <WorkflowSettings
            settings={settings}
            onChange={(next) =>
              setDefinitionBase({ ...definitionBase, settings: next })
            }
          />
          <NodeInspector
            node={nodes.find((n) => n.id === selected) as FlowNode | undefined}
            credentials={credentials}
            onParametersChange={(parameters) =>
              updateSelected((d) => ({ ...d, parameters }))
            }
            onRetryChange={(retry: Retry) =>
              updateSelected((d) => ({ ...d, retry }))
            }
            notify={setMessage}
          />
          <CredentialsPanel
            actions={actions}
            credentials={credentials}
            grants={credentialGrants}
          />
          <h2>Execution history</h2>
          <HttpPermissionsPanel actions={actions} grants={httpGrants} />
          <FolderPermissionsPanel actions={actions} grants={fileGrants} />
          <ExecutionPanel actions={actions} runs={runs} />
        </aside>
      </main>
      <footer role="status">{message}</footer>
    </div>
  );
}
