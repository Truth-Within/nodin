import { useState } from "react";
import { rpc, HttpGrant } from "../api";
import { EditorActions } from "./types";

export function HttpPermissionsPanel({
  actions,
  grants,
}: {
  actions: EditorActions;
  grants: HttpGrant[];
}) {
  const { workflowId: id, busy, save, refresh, notify, report } = actions;
  const [httpOrigin, setHttpOrigin] = useState("");
  const [httpMethods, setHttpMethods] = useState("GET");
  return (
    <details>
      <summary>HTTP permissions</summary>
      <p>
        Allow this saved workflow to contact one origin with explicit methods.
        POST, PUT, PATCH and DELETE may change remote data. Redirects are
        refused.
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
            notify("HTTP access granted to this workflow definition");
          } catch (e) {
            report(e);
          }
        }}
      >
        Save and grant HTTP access
      </button>
      {grants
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
                  notify("HTTP grant revoked");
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
  );
}
