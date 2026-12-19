# Portable workflow format, version 1 (ADR-017)

`n3n workflow export ID` and the desktop's export produce an envelope:

```json
{
  "format": "nodin-workflow",
  "formatVersion": 1,
  "workflow": { "...": "the saved workflow definition" },
  "requires": {
    "nodeTypes": ["data.set@1", "http.request@1"],
    "plugins": [{ "id": "greeting", "version": "1.0.0" }]
  },
  "credentials": [{ "alias": "my-api", "type": "bearer", "usedBy": ["call"] }]
}
```

## What an export never contains

- Secret values. Credentials appear only as the alias a node names in its `credential` parameter.
- Grants of any kind (folder, HTTP or credential).
- Absolute folder paths. Folder nodes name a folder alias, and the path lives in the local grant.
- Run history, audit events or approval state.

## Import

`n3n workflow import FILE` and the desktop accept the envelope, or bare workflow JSON as exported before envelopes existed.

- A different `format`, or a `formatVersion` newer than this build supports, is refused with a message naming the version. Nothing is saved.
- Missing plugins are refused before saving, listing every plugin id to install.
- The workflow is saved through the normal path, so every node type, port and parameter schema is validated. Saving an existing id records a new version; history is kept.
- The result reports each credential alias as `mapped` (a local credential with that id exists) or `missing`. It also states that no grants were imported.
- **Imports never grant access.** Every folder, origin and credential must be granted again by the local user, and is then bound to the imported workflow's capability fingerprint.

Tests: `crates/nodin-core/tests/portable.rs` (round trip, no secrets or paths, future-version and missing-plugin refusal, bare JSON compatibility) and the CLI tests in `crates/n3n/tests/cli.rs`.
