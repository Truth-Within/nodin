# Access grants, audit log and schema migrations

nodin never lets a workflow touch a folder, an HTTP origin or a stored
credential until the user has granted that access to the saved workflow.
Importing a workflow or installing a plugin never grants anything. Grants live
in the local SQLite database and are never exported.

This page describes the capability-bound grant model introduced in schema 7
(ADR-005), the append-only audit log, and how the database protects itself
during upgrades (ADR-013).

## Grant families

| Family | Capability | Alias (one grant per workflow and alias) | Scope |
|---|---|---|---|
| Folder | `fs.read`, or `fs.write` (read plus create) | Folder alias chosen by file nodes (`default` when a node sets none) | The folder's absolute path |
| HTTP | `net.http` | The origin (scheme, host, port) | Origin and allowed methods |
| Credential | `credential.use` | The credential id | The credential |

One workflow can hold several grants: several folders under different aliases,
several HTTP origins, and several credentials.

A file node chooses its folder with the optional `folder` parameter (the alias):

```json
{"id": "in", "type": "file.read", "parameters": {"folder": "inbox", "path": "today.csv"}}
```

## What a grant covers

When a grant is created, nodin records the **capability uses** that need it in
the saved workflow (including plugin defaults):

- folder grants: each file node that uses the alias, with its node id, type,
  path and whether it writes;
- HTTP grants: each `http.request` node whose literal URL is on the origin, with
  its method, URL and credential. A computed URL (containing `{{`) could reach
  any origin, so it is a use of every HTTP grant of the workflow;
- credential grants: each `http.request` node that sends the credential.

The uses are hashed into a fingerprint (SHA-256 over canonical JSON). Node
position, workflow name, labels, descriptions, retry settings and other nodes
are not part of it.

## Editing a workflow after granting

Each save compares every grant with the new definition:

| Change | Result | Audit event |
|---|---|---|
| Presentation only: moving or renaming nodes, renaming the workflow, labels, descriptions, retry settings | The grant stays **Active** | none |
| Fewer uses than approved (a node using it was removed) | The grant narrows to the remaining uses and stays **Active** | `grant.narrowed` |
| Any other change to the uses: a new node using it, a different path, URL, method, credential or write mode | The grant **Needs review** and is refused at run time until granted again | `grant.invalidated` |
| The uses return exactly to what was approved | The grant is **Active** again | `grant.revalidated` |

Narrowing is not reversible: adding the removed node back needs a new review.
Moving a request to another origin removes its use from the old origin's grant
and leaves the new origin ungranted, so access never widens.

At run time the engine compares the fingerprint of the workflow snapshot being
executed with the grant, and still enforces the scope (folder confinement with
cap-std, origin and method checks) on every access.

## Granting and revoking

Desktop: the **Folder permissions**, **HTTP permissions** and **Credentials**
panels save the workflow, then ask for confirmation in a native system dialog
that Rust owns. The folder itself is chosen in the native folder picker; the
web view cannot supply a path. Declining changes nothing. Each grant is listed
with its state (*Active* or *Needs review*) and can be revoked.

CLI:

```sh
n3n permissions grant-files WORKFLOW /absolute/folder [--write] [--alias inbox]
n3n permissions grant-http WORKFLOW https://api.example.com --methods GET,POST
n3n credentials grant WORKFLOW my-api
n3n permissions grants [WORKFLOW]          # every grant with id, state and use count
n3n permissions revoke GRANT_ID
n3n permissions revoke-files WORKFLOW [--alias inbox]
n3n permissions revoke-http WORKFLOW [--origin https://api.example.com]
n3n permissions audit [--workflow ID] [--limit 100]
```

Revocation affects later operations, including resumed executions. It cannot
recall an operation that already started.

## Audit log

The `audit_events` table records, with time and actor (`cli`, `desktop` or the
embedding client):

- `grant.created`, `grant.revoked`, `grant.narrowed`, `grant.invalidated`,
  `grant.revalidated`, `grant.migrated`;
- `credential.created`, `credential.replaced`, `credential.deleted` (never the
  secret);
- `plugin.installed`, `plugin.removed`;
- `workflow.deleted`.

Database triggers reject every `UPDATE` and `DELETE` on the table, so records
cannot be changed through the engine or a direct SQL connection that respects
the schema. Export of the log is planned (Milestone K).

## Schema versions and upgrades

The database records its schema version. On open:

1. A database written by a **newer** schema is refused before any write, with
   a message to use the newer nodin. Nothing is changed.
2. An older database is first copied with `VACUUM INTO` to
   `NODIN_HOME/backups/nodin-rust-schema{N}-{timestamp}-{suffix}.sqlite`.
3. The migration runs in one `BEGIN IMMEDIATE` transaction that re-checks the
   version inside it. A failure rolls back completely and leaves the old data
   and grants unchanged.

### Migration from schema 6

Each schema-6 grant becomes one grant with an identical scope (same folder and
write mode, same origin and methods, same credential); a migration never widens
access. Its uses come from the definition that was originally approved. It is
*Active* only if that definition equals the current saved workflow; otherwise it
*Needs review*, as before. Each migrated grant writes a `grant.migrated` event.

The old tables are renamed `legacy_file_grants`, `legacy_http_grants` and
`legacy_credential_grants` and kept read-only for analysis. An older nodin
binary opened on a migrated database recreates its own grant tables empty and
therefore refuses access instead of honouring grants revoked by the newer
version.

`n3n doctor` reports database integrity, schema version, journal mode, grants
needing review, runs still marked running, and whether the OS credential store
is reachable. It exits with status 3 when a check fails.

## Verification

- `cargo test -p nodin-core --test grants`: presentation and access edits,
  narrowing, several folder aliases and HTTP origins, computed URLs, method and
  credential changes, audit append-only and event coverage, migration from a
  real schema-6 database (valid, stale, backup), the never-wider property, the
  older-binary behaviour, refusal of newer schemas and rollback on failure.
- `cargo test -p n3n --test cli`: grant listing, revocation by id, audit and
  `doctor`.
- The desktop smoke suite (in CI on Linux, Windows and macOS) drives the native
  confirmation flows, including declined confirmations and a layout edit that
  keeps a grant valid.
