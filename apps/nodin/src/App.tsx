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
  const [config, setConfig] = useState("{}");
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
    (c: Connection) => setEdges((e) => addEdge(c, e)),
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
    setNodes(
      w.nodes.map((n, i) => ({
        id: n.id,
        position: n.position || { x: 60 + i * 240, y: 120 },
        data: {
          label: n.type,
          kind: n.type,
          parameters: n.parameters,
          definition: n,
        },
      })),
    );
    setEdges(
      w.connections.map((e, i) => ({
        id: "e" + i,
        source: e.from,
        target: e.to,
        label: e.port,
        sourceHandle: null,
        data: { port: e.port },
      })),
    );
    setSelected(null);
  }
  function add(kind: string) {
    if (!id) setId("wf_" + crypto.randomUUID());
    const nid = "n_" + crypto.randomUUID();
    setNodes((ns) => [
      ...ns,
      {
        id: nid,
        position: {
          x: 80 + (ns.length % 3) * 240,
          y: 100 + Math.floor(ns.length / 3) * 140,
        },
        data: {
          label: kind,
          kind,
          parameters:
            kind === "data.set"
              ? { value: "Hello from nodin" }
              : kind === "flow.delay"
                ? { seconds: 1 }
                : {},
        },
      },
    ]);
  }
  function definition(): Workflow {
    return {
      ...definitionBase,
      schemaVersion: 1,
      id,
      name,
      nodes: nodes.map((n) => ({
        ...((n.data.definition as Record<string, unknown>) || {}),
        id: n.id,
        type: String(n.data.kind),
        parameters: n.data.parameters,
        position: n.position,
      })),
      connections: edges.map((e) => ({
        from: e.source,
        to: e.target,
        port: String(e.data?.port || "out"),
      })),
    };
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
  function applyParameters() {
    try {
      const parameters = JSON.parse(config);
      setNodes((ns) =>
        ns.map((n) =>
          n.id === selected ? { ...n, data: { ...n.data, parameters } } : n,
        ),
      );
      setMessage("Parameters applied; save to persist");
    } catch (e) {
      report(e);
    }
  }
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
          onSelectNode={(n) => {
            setSelected(n.id);
            setConfig(JSON.stringify(n.data.parameters, null, 2));
          }}
          onDropKind={(kind) => {
            if (library.includes(kind)) add(kind);
          }}
          light={light}
        />
        <aside className="inspector">
          <NodeInspector
            node={nodes.find((n) => n.id === selected)}
            config={config}
            onConfigChange={setConfig}
            onApply={applyParameters}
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
