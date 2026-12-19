import { useState } from "react";
import { rpc, confirmed, isCancelled, CredentialGrant } from "../api";
import { GrantState } from "./GrantState";
import { EditorActions } from "./types";

type Props = {
  actions: EditorActions;
  credentials: { id: string }[];
  grants: CredentialGrant[];
};

export function CredentialsPanel({ actions, credentials, grants }: Props) {
  const {
    workflowId: id,
    busy,
    setBusy,
    save,
    refresh,
    notify,
    report,
  } = actions;
  const [credentialId, setCredentialId] = useState("");
  const [credentialSecret, setCredentialSecret] = useState("");
  const [replaceCredential, setReplaceCredential] = useState(false);
  return (
    <details>
      <summary>Credentials</summary>
      <p>
        Bearer tokens are stored in your operating system’s secure store. Each
        workflow needs separate credential and HTTP permissions.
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
              { id: credentialId, secret, replace: replaceCredential },
            );
            await refresh();
            notify(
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
                const result = await confirmed.grantCredential(id, c.id);
                if (isCancelled(result)) {
                  notify("Credential access not granted");
                  return;
                }
                await refresh();
                notify("Credential granted to this workflow");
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
                const result = await confirmed.deleteCredential(c.id);
                if (isCancelled(result)) {
                  notify("Credential kept");
                  return;
                }
                await refresh();
                notify("Credential deleted");
              } catch (e) {
                report(e);
              }
            }}
          >
            Delete credential {c.id}
          </button>
        </div>
      ))}
      {grants
        .filter((g) => g.workflow === id)
        .map((g) => (
          <button
            key={g.id}
            title={
              g.state === "valid"
                ? "Active"
                : "Needs review: the requests using it changed"
            }
            onClick={async () => {
              try {
                await rpc("credential_revoke", {
                  workflow: id,
                  credential: g.credential,
                });
                await refresh();
                notify("Credential access revoked");
              } catch (e) {
                report(e);
              }
            }}
          >
            Revoke credential {g.credential}
            {g.state !== "valid" && (
              <>
                {" "}
                <GrantState state={g.state} />
              </>
            )}
          </button>
        ))}
    </details>
  );
}
