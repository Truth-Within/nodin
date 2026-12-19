# Native declarative integration SDK (schemas 1 and 2)

The Rust engine accepts JSON manifests matching `sdk/plugin.schema.json`. A manifest defines one reusable data node. Schema 1 is a local, unsigned manifest. Schema 2 adds a publisher and is installed only as a signed package (see [Signed packages](#signed-packages-schema-2-adr-015)). Installation stores JSON in SQLite and never executes package scripts or loads third-party code. No Node or Python runtime is required. `examples/hello-plugin.json` is a working example.

```sh
n3n plugins validate examples/hello-plugin.json
n3n plugins install examples/hello-plugin.json --allow-unsigned
n3n plugins list
n3n integrations list
n3n plugins install examples/hello-plugin.json --allow-unsigned --replace
n3n plugins remove greeting
```

The installed node type is `plugin.greeting`. In the desktop, expand **Manage integrations**, paste the manifest, and choose **Install integration**. Existing ids require the explicit replacement checkbox. Installed nodes appear in the searchable library after installation or Refresh. CLI and desktop share the registry through the same state directory.

## Contract and security

Unsigned schema-1 manifests are a development mode (DE-3). The CLI installs one only with `--allow-unsigned`, and the desktop only after a native confirmation that names the plugin; declining installs nothing. Plugins installed before this rule keep working, labelled `local-unsigned`.

Required fields: schemaVersion (1, or 2 with a `publisher` of 1–120 characters), id (1–80 ASCII letters, digits, underscore or hyphen), name, version, and base. Optional description, parameters object and permissions array. Unknown fields are rejected. Supported bases are `data.set`, `data.identity` and `data.map`. Permissions must be empty. The core rejects privileged bases, recursive plugin aliases and manifests larger than 256 KiB. CLI file reads are bounded before parsing. The interface does not offer arbitrary script execution.

Manifest parameters supply defaults. Node parameters override defaults at the top level, and the normal expression resolver applies afterward. Node retry and position fields remain unchanged. Output is JSON and normal engine output/map limits apply. Errors are reported through the shared engine's failure contracts.

A saved workflow retains its `plugin.id` reference. At execution start, the engine resolves all plugin nodes and stores the exact manifest and effective parameters in the execution snapshot. An approval checkpoint resumes this snapshot even if a plugin was subsequently updated or removed. New executions use the current installed definition; removing a plugin prevents new dependent executions. A version string is metadata, not a semver dependency solver.

## Reproducible demo I

Install the example above, import `examples/rust-plugin.json`, run `n3n workflow run rust-plugin`, then inspect `n3n runs`. Its result contains a greeting produced by the installed node. Export retains the plugin reference; it does not bundle the manifest. Removing greeting makes new execution fail with an explicit missing-plugin error. Reinstalling restores it.

`cargo test -p nodin-core --test plugins` covers persistence, parameter overrides, forbidden capabilities, updates, removal and approval snapshot stability. Native CLI lifecycle coverage is in `crates/n3n/tests/cli.rs`. Desktop integration smoke testing is recorded separately.

## Signed packages (schema 2, ADR-015)

A schema-2 manifest is distributed as a JSON package matching `sdk/plugin-package.schema.json`:

```json
{"format":"nodin-plugin-package","formatVersion":1,
 "manifest":{"schemaVersion":2,"publisher":"Example Ltd", "...":"..."},
 "signature":{"algorithm":"ed25519","keyId":"<32 hex>","publicKey":"<64 hex>",
              "contentHash":"<64 hex>","value":"<128 hex>"}}
```

How the fields are computed:

- `contentHash` is the SHA-256 of the manifest's canonical JSON (keys sorted, no whitespace), computed on the manifest as the engine parses it.
- `value` is an ed25519 signature over the bytes `nodin-plugin-v2\n` followed by `contentHash`.
- `keyId` is the first 16 bytes of SHA-256(public key), in hex.

At install, the engine refuses a package when:

- the hash or signature does not verify;
- the key id does not match the public key;
- the manifest is not schema 2;
- the signing key is not in the local trust store;
- the key or the plugin id is revoked.

Publisher workflow:

```sh
n3n plugins keygen --out publisher-key.json      # 0600, refuses to overwrite; keep it secret
n3n plugins sign manifest.json --key publisher-key.json --out greeting.nodin-plugin.json
```

The key file is written with mode 0600 (on Unix) and is never read by the engine. Only the public key travels in the package.

User workflow:

```sh
n3n trust add "Example Ltd" <publicKey hex>      # after checking the key with the publisher
n3n plugins install greeting.nodin-plugin.json   # format detected automatically
n3n plugins list                                 # shows trust: signed / local-unsigned / revoked / untrusted
```

### Trust states and revocation

| State | Meaning | Can run |
|---|---|---|
| `local-unsigned` | A schema-1 manifest installed locally. Data-only, no publisher claim | yes |
| `signed` | Installed from a package whose key is still trusted | yes |
| `untrusted` | Its signing key was removed from the trust store after install | no |
| `revoked` | The plugin id or its signing key is on the revocation list | no |

- `n3n plugins revoke ID --reason …` and `n3n trust revoke KEY_ID --reason …` add entries to the local revocation list. `unrevoke` removes them.
- Blocked plugins disappear from the integration list and the node catalogue.
- The engine checks trust before any state change, at:
  - starting a run;
  - approving a paused run;
  - resuming a run.
  A run that is waiting for approval stays `waiting_approval` if its plugin is revoked, rather than continuing.
- A revoked plugin id cannot be reinstalled until it is unrevoked.
- Every trust, revocation and install event is written to the append-only audit log.

The desktop shows the trust state beside each installed integration, and asks for native confirmation before removing one.

### Still not implemented

- Executable plugin code: WASM modules arrive in Milestone I (see [wasm-runtime-spike.md](../architecture/wasm-runtime-spike.md)).
- A hosted registry or marketplace.
- Automatic dependency installation.
- Remote revocation feeds.

The SDK's licence and publication are an open owner decision (ADR-022), so no SDK package is published. This declarative contract is language-neutral JSON, not evidence that executable SDK adapters exist.
