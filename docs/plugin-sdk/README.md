# Native declarative integration SDK, schema 1

The Rust engine accepts JSON manifests matching `sdk/plugin.schema.json`. A manifest defines one reusable data node. Installation stores JSON in SQLite and never executes package scripts or loads third-party code. No Node or Python runtime is required. `examples/hello-plugin.json` is a working example.

```sh
n3n plugins validate examples/hello-plugin.json
n3n plugins install examples/hello-plugin.json
n3n plugins list
n3n integrations list
n3n plugins install examples/hello-plugin.json --replace
n3n plugins remove greeting
```

The installed node type is `plugin.greeting`. In the desktop, expand **Manage integrations**, paste the manifest, and choose **Install integration**. Existing ids require the explicit replacement checkbox. Installed nodes appear in the searchable library after installation or Refresh. CLI and desktop share the registry through the same state directory.

## Contract and security

Required fields: schemaVersion (1), id (1–80 ASCII letters, digits, underscore or hyphen), name, version, and base. Optional description, parameters object and permissions array. Unknown fields are rejected. Supported bases are `data.set`, `data.identity` and `data.map`. Permissions must be empty. The core rejects privileged bases, recursive plugin aliases and manifests larger than 256 KiB. CLI file reads are bounded before parsing. The interface does not offer arbitrary script execution.

Manifest parameters supply defaults. Node parameters override defaults at the top level, and the normal expression resolver applies afterward. Node retry and position fields remain unchanged. Output is JSON and normal engine output/map limits apply. Errors are reported through the shared engine's failure contracts.

A saved workflow retains its `plugin.id` reference. At execution start, the engine resolves all plugin nodes and stores the exact manifest and effective parameters in the execution snapshot. An approval checkpoint resumes this snapshot even if a plugin was subsequently updated or removed. New executions use the current installed definition; removing a plugin prevents new dependent executions. A version string is metadata, not a semver dependency solver.

## Reproducible demo I

Install the example above, import `examples/rust-plugin.json`, run `n3n workflow run rust-plugin`, then inspect `n3n runs`. Its result contains a greeting produced by the installed node. Export retains the plugin reference; it does not bundle the manifest. Removing greeting makes new execution fail with an explicit missing-plugin error. Reinstalling restores it.

`cargo test -p nodin-core --test plugins` covers persistence, parameter overrides, forbidden capabilities, updates, removal and approval snapshot stability. Native CLI lifecycle coverage is in `crates/n3n/tests/cli.rs`. Desktop integration smoke testing is recorded separately.

Executable Rust/JavaScript/Python adapters, package archives, signatures, hosted registries and automatic dependency installation remain unimplemented. This declarative contract is language-neutral JSON, not evidence that executable SDK adapters exist.
