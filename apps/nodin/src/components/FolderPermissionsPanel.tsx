import { useState } from "react";
import { rpc, confirmed, isCancelled, FileGrant } from "../api";
import { EditorActions } from "./types";
import { GrantState } from "./GrantState";

export function FolderPermissionsPanel({
  actions,
  grants,
}: {
  actions: EditorActions;
  grants: FileGrant[];
}) {
  const { workflowId: id, busy, save, refresh, notify, report } = actions;
  const [alias, setAlias] = useState("default");
  const [allowWrite, setAllowWrite] = useState(false);
  const own = grants.filter((g) => g.workflow === id);
  return (
    <details>
      <summary>Folder permissions</summary>
      <p>
        Grant this workflow access to folders. File nodes choose a folder by its
        alias (nodes without one use <code>default</code>). Moving nodes or
        renaming them keeps access; changing what a node reads or writes needs a
        new grant. You choose the folder and confirm in a system dialog.
      </p>
      <label>
        Folder alias
        <input
          aria-label="Folder alias"
          value={alias}
          onChange={(e) => setAlias(e.target.value)}
        />
      </label>
      <label>
        <input
          type="checkbox"
          checked={allowWrite}
          onChange={(e) => setAllowWrite(e.target.checked)}
        />
        Allow creating files and directories
      </label>
      <button
        disabled={!id || !alias || busy}
        onClick={async () => {
          try {
            await save();
            const result = await confirmed.grantFolder(id, alias, allowWrite);
            if (isCancelled(result)) {
              notify("Folder access not granted");
              return;
            }
            await refresh();
            notify(`Folder access granted under the alias "${alias}"`);
          } catch (e) {
            report(e);
          }
        }}
      >
        Save, choose folder and grant access
      </button>
      {own.length > 0 && (
        <ul className="grant-list" aria-label="Folder grants">
          {own.map((g) => (
            <li key={g.id}>
              <span>
                <code>{g.alias}</code> {g.root} —{" "}
                {g.writable ? "Read and create" : "Read only"}{" "}
                <GrantState state={g.state} />
              </span>
              <button
                aria-label={`Revoke folder access ${g.alias}`}
                onClick={async () => {
                  try {
                    await rpc("revoke_grant", { id: g.id });
                    await refresh();
                    notify("Folder grant revoked");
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
