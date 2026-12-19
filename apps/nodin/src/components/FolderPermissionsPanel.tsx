import { useState } from "react";
import { rpc, FileGrant } from "../api";
import { EditorActions } from "./types";

export function FolderPermissionsPanel({
  actions,
  grants,
}: {
  actions: EditorActions;
  grants: FileGrant[];
}) {
  const { workflowId: id, busy, save, refresh, notify, report } = actions;
  const [folderRoot, setFolderRoot] = useState("");
  const [allowWrite, setAllowWrite] = useState(false);
  return (
    <details>
      <summary>Folder permissions</summary>
      <p>
        Grant this saved workflow access to one folder. Changes require a new
        grant. Imported workflows receive no access automatically.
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
            notify("Folder access granted to this workflow definition");
          } catch (e) {
            report(e);
          }
        }}
      >
        Save and grant folder access
      </button>
      {grants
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
                  notify("Folder grant revoked");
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
  );
}
