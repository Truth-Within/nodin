> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# Declarative integration SDK, schema 1
Use `sdk/plugin.schema.json` and `examples/hello-plugin.json`. Installation stores a manifest locally; no script or package manager runs. A plugin maps to a built-in data-only primitive. It accepts parameters and emits JSON. Engine errors become persisted node failures.

```sh
n3n plugins install examples/hello-plugin.json
n3n plugins list
n3n integrations list
n3n plugins remove greeting
```

The resulting node type is `plugin.greeting`. Supported bases: data.set, data.identity, data.map, data.filter, data.sort. Host permissions must be empty. Reinstalling an ID replaces its manifest. Removal makes dependent workflows invalid until the plugin is restored.

Compatibility is limited to manifest schema 1. Semver resolution, executable packages, signing, a hosted marketplace, dependency installation and SDK documentation generation are not implemented. Updates can change a plugin used by a saved workflow; freeze plugin definitions operationally until execution-level plugin version pinning is implemented.
