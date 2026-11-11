import React, { useCallback, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import {
  ReactFlow,
  Background,
  Controls,
  MiniMap,
  addEdge,
  useNodesState,
  useEdgesState,
  Connection,
  Node,
  Edge,
} from "@xyflow/react";
import { invoke } from "@tauri-apps/api/core";
import "@xyflow/react/dist/style.css";
import "./style.css";
type Run = {
  id: string;
  workflow_id: string;
  status: string;
  waitingNode?: string;
};
type Workflow = {
  [key: string]: unknown;
  schemaVersion: number;
  id: string;
  name: string;
  nodes: {
    id: string;
    type: string;
    parameters: unknown;
    position?: { x: number; y: number };
  }[];
  connections: { from: string; to: string; port: string }[];
};
const rpc = <T,>(method: string, payload: unknown = {}): Promise<T> =>
  invoke("engine_call", { method, payload });
function App() {
  const [nodes, setNodes, onNodesChange] = useNodesState<Node>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  const [definitionBase, setDefinitionBase] = useState<Record<string, unknown>>(
    {},
  );
  const [id, setId] = useState("");
  const [name, setName] = useState("Untitled workflow");
  const [workflows, setWorkflows] = useState<{ id: string; name: string }[]>(
    [],
  );
  const [library, setLibrary] = useState<string[]>([]);
  const [folderRoot, setFolderRoot] = useState("");
  const [credentialId, setCredentialId] = useState("");
  const [credentialSecret, setCredentialSecret] = useState("");
  const [replaceCredential, setReplaceCredential] = useState(false);
  const [credentials, setCredentials] = useState<{ id: string }[]>([]);
  const [credentialGrants, setCredentialGrants] = useState<
    { workflow: string; credential: string }[]
  >([]);
  const [httpOrigin, setHttpOrigin] = useState("");
  const [httpMethods, setHttpMethods] = useState("GET");
  const [httpGrants, setHttpGrants] = useState<
    { workflow: string; origin: string; methods: string[] }[]
  >([]);
  const [allowWrite, setAllowWrite] = useState(false);
  const [fileGrants, setFileGrants] = useState<
    { workflow: string; root: string; writable: boolean }[]
  >([]);
  const [plugins, setPlugins] = useState<
    { id: string; name: string; version: string }[]
  >([]);
  const [manifest, setManifest] = useState("");
  const [replacePlugin, setReplacePlugin] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [config, setConfig] = useState("{}");
  const [message, setMessage] = useState("Ready");
  const [runs, setRuns] = useState<Run[]>([]);
  const [pendingResume, setPendingResume] = useState<Run | null>(null);
  const [busy, setBusy] = useState(false);
  const [light, setLight] = useState(false);
  const [search, setSearch] = useState("");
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
  return (
    <div className={light ? "app light" : "app"}>
      <header>
        <strong>⨝ nodin</strong>
        <span className="tagline">The Knot Tied Inside.</span>
        <input
          aria-label="Workflow name"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <button onClick={newWorkflow}>New</button>
        <button onClick={() => save().catch(report)}>Save</button>
        <button className="primary" disabled={busy} onClick={execute}>
          {busy ? "Running…" : "Run workflow"}
        </button>
        <button onClick={() => setLight(!light)}>Theme</button>
      </header>
      <main>
        <aside>
          <h2>Workflows</h2>
          <select
            aria-label="Open workflow"
            value={id}
            onChange={(e) => load(e.target.value).catch(report)}
          >
            <option value="">Choose a workflow</option>
            {workflows.map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
          <h2>Node library</h2>
          <input
            aria-label="Search nodes"
            placeholder="Search nodes…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          {library
            .filter((k) => k.includes(search))
            .map((k) => (
              <button
                className="library"
                key={k}
                draggable
                onDragStart={(e) => e.dataTransfer.setData("nodin/type", k)}
                onClick={() => add(k)}
              >
                {k}
              </button>
            ))}
          <p className="muted">
            Rust migration preview. Only the nodes listed here are available.
          </p>
          <details>
            <summary>Manage integrations</summary>
            <p>
              Install a declarative JSON manifest. These integrations cannot
              access files, commands or the network.
            </p>
            <textarea
              aria-label="Plugin manifest JSON"
              value={manifest}
              onChange={(e) => setManifest(e.target.value)}
            />
            <label>
              <input
                type="checkbox"
                checked={replacePlugin}
                onChange={(e) => setReplacePlugin(e.target.checked)}
              />
              Replace existing version
            </label>
            <button
              onClick={async () => {
                try {
                  await rpc("plugin_install", {
                    manifest: JSON.parse(manifest),
                    replace: replacePlugin,
                  });
                  await refresh();
                  setMessage("Integration installed");
                } catch (e) {
                  report(e);
                }
              }}
            >
              Install integration
            </button>
            {plugins.map((p) => (
              <div key={p.id}>
                <p>
                  {p.name} ({p.version})
                </p>
                <button
                  onClick={async () => {
                    try {
                      await rpc("plugin_remove", { id: p.id });
                      await refresh();
                      setMessage(
                        "Integration removed; dependent workflows cannot start until reinstalled",
                      );
                    } catch (e) {
                      report(e);
                    }
                  }}
                >
                  Remove {p.id}
                </button>
              </div>
            ))}
          </details>
        </aside>
        <section
          className="canvas"
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault();
            const kind = e.dataTransfer.getData("nodin/type");
            if (library.includes(kind)) add(kind);
          }}
        >
          <ReactFlow
            nodes={nodes}
            edges={edges}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onConnect={connect}
            onNodeClick={(_, n) => {
              setSelected(n.id);
              setConfig(JSON.stringify(n.data.parameters, null, 2));
            }}
            fitView
            colorMode={light ? "light" : "dark"}
          >
            <Background />
            <Controls />
            <MiniMap />
          </ReactFlow>
        </section>
        <aside className="inspector">
          <h2>Node configuration</h2>
          {selected ? (
            <>
              <p>{String(nodes.find((n) => n.id === selected)?.data.kind)}</p>
              <textarea
                aria-label="Node parameters JSON"
                value={config}
                onChange={(e) => setConfig(e.target.value)}
              />
              <button
                onClick={() => {
                  try {
                    const parameters = JSON.parse(config);
                    setNodes((ns) =>
                      ns.map((n) =>
                        n.id === selected
                          ? { ...n, data: { ...n.data, parameters } }
                          : n,
                      ),
                    );
                    setMessage("Parameters applied; save to persist");
                  } catch (e) {
                    report(e);
                  }
                }}
              >
                Apply parameters
              </button>
            </>
          ) : (
            <p className="muted">
              Select a node to edit its parameters. Connect the lower handle to
              another node’s upper handle.
            </p>
          )}
          <details>
            <summary>Credentials</summary>
            <p>
              Bearer tokens are stored in your operating system’s secure store.
              Each workflow needs separate credential and HTTP permissions.
            </p>
            <input
              aria-label="Credential identifier"
              placeholder="Credential identifier"
              value={credentialId}
              onChange={(e) => setCredentialId(e.target.value)}
            />
            <input
              aria-label="Bearer token"
              type="password"
              autoComplete="off"
              value={credentialSecret}
              onChange={(e) => setCredentialSecret(e.target.value)}
            />
            <label>
              <input
                type="checkbox"
                checked={replaceCredential}
                onChange={(e) => setReplaceCredential(e.target.checked)}
              />
              Replace existing credential (revokes its grants)
            </label>
            <button
              disabled={!credentialId || !credentialSecret || busy}
              onClick={async () => {
                const secret = credentialSecret;
                setCredentialSecret("");
                setBusy(true);
                try {
                  const stored = await rpc<{ oldEntryRemoved: boolean }>(
                    "credential_set",
                    {
                      id: credentialId,
                      secret,
                      replace: replaceCredential,
                    },
                  );
                  await refresh();
                  setMessage(
                    stored.oldEntryRemoved
                      ? "Credential stored securely"
                      : "Credential stored; remove the obsolete nodin entry using your OS credential manager",
                  );
                } catch (e) {
                  report(e);
                } finally {
                  setBusy(false);
                }
              }}
            >
              Store credential
            </button>
            {credentials.map((c) => (
              <div key={c.id}>
                <code>{c.id}</code>
                <button
                  disabled={!id || busy}
                  onClick={async () => {
                    try {
                      await save();
                      await rpc("credential_grant", {
                        workflow: id,
                        credential: c.id,
                      });
                      await refresh();
                      setMessage(
                        "Credential granted to this workflow definition",
                      );
                    } catch (e) {
                      report(e);
                    }
                  }}
                >
                  Grant {c.id} to workflow
                </button>
                <button
                  disabled={busy}
                  onClick={async () => {
                    try {
                      await rpc("credential_delete", { id: c.id });
                      await refresh();
                      setMessage("Credential deleted");
                    } catch (e) {
                      report(e);
                    }
                  }}
                >
                  Delete credential {c.id}
                </button>
              </div>
            ))}
            {credentialGrants
              .filter((g) => g.workflow === id)
              .map((g) => (
                <button
                  key={g.credential}
                  onClick={async () => {
                    try {
                      await rpc("credential_revoke", {
                        workflow: id,
                        credential: g.credential,
                      });
                      await refresh();
                      setMessage("Credential access revoked");
                    } catch (e) {
                      report(e);
                    }
                  }}
                >
                  Revoke credential {g.credential}
                </button>
              ))}
          </details>
          <h2>Execution history</h2>
          <details>
            <summary>HTTP permissions</summary>
            <p>
              Allow this saved workflow to contact one origin with explicit
              methods. POST, PUT, PATCH and DELETE may change remote data.
              Redirects are refused.
            </p>
            <input
              aria-label="Allowed HTTP origin"
              placeholder="https://example.com"
              value={httpOrigin}
              onChange={(e) => setHttpOrigin(e.target.value)}
            />
            <input
              aria-label="Allowed HTTP methods"
              value={httpMethods}
              onChange={(e) => setHttpMethods(e.target.value)}
            />
            <button
              disabled={!id || !httpOrigin || busy}
              onClick={async () => {
                try {
                  await save();
                  await rpc("grant_http", {
                    id,
                    origin: httpOrigin,
                    methods: httpMethods.split(",").map((m) => m.trim()),
                  });
                  await refresh();
                  setMessage("HTTP access granted to this workflow definition");
                } catch (e) {
                  report(e);
                }
              }}
            >
              Save and grant HTTP access
            </button>
            {httpGrants
              .filter((g) => g.workflow === id)
              .map((g) => (
                <div key={g.workflow}>
                  <p>
                    {g.origin} — {g.methods.join(", ")}
                  </p>
                  <button
                    onClick={async () => {
                      try {
                        await rpc("revoke_http", { id });
                        await refresh();
                        setMessage("HTTP grant revoked");
                      } catch (e) {
                        report(e);
                      }
                    }}
                  >
                    Revoke HTTP access
                  </button>
                </div>
              ))}
          </details>
          <details>
            <summary>Folder permissions</summary>
            <p>
              Grant this saved workflow access to one folder. Changes require a
              new grant. Imported workflows receive no access automatically.
            </p>
            <input
              aria-label="Granted folder path"
              placeholder="Absolute folder path"
              value={folderRoot}
              onChange={(e) => setFolderRoot(e.target.value)}
            />
            <label>
              <input
                type="checkbox"
                checked={allowWrite}
                onChange={(e) => setAllowWrite(e.target.checked)}
              />
              Allow creating files and directories
            </label>
            <button
              disabled={!id || !folderRoot || busy}
              onClick={async () => {
                try {
                  await save();
                  await rpc("grant_files", {
                    id,
                    root: folderRoot,
                    write: allowWrite,
                  });
                  await refresh();
                  setMessage(
                    "Folder access granted to this workflow definition",
                  );
                } catch (e) {
                  report(e);
                }
              }}
            >
              Save and grant folder access
            </button>
            {fileGrants
              .filter((g) => g.workflow === id)
              .map((g) => (
                <div key={g.workflow}>
                  <p>
                    {g.root} — {g.writable ? "Read and create" : "Read only"}
                  </p>
                  <button
                    onClick={async () => {
                      try {
                        await rpc("revoke_files", { id });
                        await refresh();
                        setMessage("Folder grant revoked");
                      } catch (e) {
                        report(e);
                      }
                    }}
                  >
                    Revoke folder access
                  </button>
                </div>
              ))}
          </details>
          {pendingResume && (
            <section role="dialog" aria-label="Review execution recovery">
              <h3>Review before resuming</h3>
              <p>
                An interrupted operation may already have changed files or
                remote data. Completed steps stay completed; unfinished steps
                may repeat effects. Active executions cannot resume.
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
                    setMessage("Resumed execution " + result.status);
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
          <button onClick={() => refresh().catch(report)}>Refresh</button>
          {runs
            .filter((r) =>
              ["running", "failed", "timed_out"].includes(r.status),
            )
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
            .filter((r) => ["running", "waiting_approval"].includes(r.status))
            .map((r) => (
              <button
                key={"cancel-" + r.id}
                onClick={async () => {
                  try {
                    await rpc("cancel", { id: r.id });
                    setMessage("Cancellation requested");
                    await refresh();
                  } catch (e) {
                    report(e);
                  }
                }}
              >
                Cancel {r.workflow_id} ({r.id.slice(0, 8)})
              </button>
            ))}
          {runs
            .filter((r) => r.status === "waiting_approval")
            .map((r) => (
              <button
                key={r.id}
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const result = await rpc<Run>("approve", { id: r.id });
                    setMessage("Execution " + result.status);
                    await refresh();
                  } catch (e) {
                    report(e);
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Approve and resume {r.workflow_id} ({r.id.slice(0, 8)})
              </button>
            ))}
          <pre>{JSON.stringify(runs.slice(0, 5), null, 2)}</pre>
        </aside>
      </main>
      <footer role="status">{message}</footer>
    </div>
  );
}
createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

invoke<boolean>("smoke_enabled")
  .then((enabled) => {
    if (enabled) import("./smoke").then((m) => m.runSmoke());
  })
  .catch(() => {});
