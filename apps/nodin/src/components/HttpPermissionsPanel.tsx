import { useState } from "react";
import { rpc, confirmed, isCancelled, HttpGrant } from "../api";
import { EditorActions } from "./types";
import { GrantState } from "./GrantState";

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
  const own = grants.filter((g) => g.workflow === id);
  return (
    <details>
      <summary>HTTP permissions</summary>
      <p>
        Allow this workflow to contact origins with explicit methods; each
        origin is a separate grant. POST, PUT, PATCH and DELETE may change
        remote data. Redirects are refused. You confirm each grant in a system
        dialog.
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
            const result = await confirmed.grantHttp(
              id,
              httpOrigin,
              httpMethods
                .split(",")
                .map((m) => m.trim())
                .filter(Boolean),
            );
            if (isCancelled(result)) {
              notify("HTTP access not granted");
              return;
            }
            await refresh();
            notify("HTTP access granted to this workflow");
          } catch (e) {
            report(e);
          }
        }}
      >
        Save and grant HTTP access
      </button>
      {own.length > 0 && (
        <ul className="grant-list" aria-label="HTTP grants">
          {own.map((g) => (
            <li key={g.id}>
              <span>
                {g.origin} — {g.methods.join(", ")}{" "}
                <GrantState state={g.state} />
              </span>
              <button
                aria-label={`Revoke HTTP access ${g.origin}`}
                onClick={async () => {
                  try {
                    await rpc("revoke_grant", { id: g.id });
                    await refresh();
                    notify("HTTP grant revoked");
                  } catch (e) {
                    report(e);
                  }
                }}
              >
                Revoke
              </button>
            </li>
          ))}
        </ul>
      )}
    </details>
  );
}
