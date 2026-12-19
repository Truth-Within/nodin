import { useState } from "react";
import {
  rpc,
  confirmed,
  isCancelled,
  trustLabel,
  PluginSummary,
  WorkflowSummary,
} from "../api";

type Props = {
  workflowId: string;
  workflows: WorkflowSummary[];
  onOpen: (id: string) => void;
  library: string[];
  onAdd: (kind: string) => void;
  plugins: PluginSummary[];
  refresh: () => Promise<void>;
  notify: (message: string) => void;
  report: (error: unknown) => void;
};

export function Sidebar(props: Props) {
  const [search, setSearch] = useState("");
  const [manifest, setManifest] = useState("");
  const [replacePlugin, setReplacePlugin] = useState(false);
  return (
    <aside>
      <h2>Workflows</h2>
      <select
        aria-label="Open workflow"
        value={props.workflowId}
        onChange={(e) => props.onOpen(e.target.value)}
      >
        <option value="">Choose a workflow</option>
        {props.workflows.map((w) => (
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
      {props.library
        .filter((k) => k.includes(search))
        .map((k) => (
          <button
            className="library"
            key={k}
            draggable
            onDragStart={(e) => e.dataTransfer.setData("nodin/type", k)}
            onClick={() => props.onAdd(k)}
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
          Install a declarative JSON manifest. These integrations cannot access
          files, commands or the network.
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
              const result = await confirmed.installPlugin(
                JSON.parse(manifest),
                replacePlugin,
              );
              if (isCancelled(result)) {
                props.notify("Unsigned integration not installed");
                return;
              }
              await props.refresh();
              props.notify("Integration installed");
            } catch (e) {
              props.report(e);
            }
          }}
        >
          Install integration
        </button>
        {props.plugins.map((p) => (
          <div key={p.id}>
            <p>
              {p.name} ({p.version}){" "}
              <span className="trust" data-trust={p.trust}>
                {trustLabel(p.trust)}
              </span>
            </p>
            <button
              onClick={async () => {
                try {
                  const result = await confirmed.removePlugin(p.id);
                  if (isCancelled(result)) {
                    props.notify("Integration kept");
                    return;
                  }
                  await props.refresh();
                  props.notify(
                    "Integration removed; dependent workflows cannot start until reinstalled",
                  );
                } catch (e) {
                  props.report(e);
                }
              }}
            >
              Remove {p.id}
            </button>
          </div>
        ))}
      </details>
    </aside>
  );
}
