# Node registry and versioned node types (ADR-001)

Every node type the engine can run is described by one `NodeDescriptor` in `crates/nodin-core/src/registry.rs`. The registry is the single source for:

- validation;
- execution dispatch;
- the capabilities that feed grants (ADR-005);
- the parameter schemas the desktop turns into forms;
- `n3n nodes list|describe`.

## Descriptor

| Field | Purpose |
|---|---|
| `kind`, `version` | Type id `kind@version`, for example `http.request@1` |
| `title`, `category`, `description` | Catalogue and editor text |
| `ports` | Output ports. Only `logic.if` has `true` and `false` ports besides `out`, and `validate` refuses conditional ports from any other source |
| `capabilities` | `Folder { write }` (`fs.read` / `fs.write`), `Http` (`net.http`), `Credential` (`credential.use`) |
| `pauses_for_approval` | `flow.approval` stops the run in `waiting_approval` |
| `parameters` / `output` | JSON Schema subset (below) |
| `handler` | `NodeHandler::execute(NodeContext)`, which returns the node's JSON output |

Built-in types (13): `trigger.manual`, `data.identity`, `data.set`, `data.map`, `logic.if`, `flow.delay`, `flow.fail`, `flow.approval`, `file.read`, `file.create`, `file.list`, `file.mkdir`, `http.request`. All are version 1. Plugin nodes (`plugin.<id>`) wrap a data-only base type and appear in the catalogue with their trust state.

## Versions and pinning

- A workflow may name a type with or without a version. `data.set` resolves to `data.set@1`, exactly as before the registry existed, so saved workflows do not change.
- Each new run records `nodeTypes: {nodeId: "type@version"}` and `expressionLanguage`: the workflow's `settings.expressionLanguage`, 1 when absent (docs/workflow-engine/expressions.md). Resume and approval execute the pinned version, even after a newer version is added.
- A run whose pins this engine cannot honour (a newer expression-language version, or a pinned type that is not registered) is refused before approval or resume change any state, and stays `waiting_approval` or failed for a newer release to continue.
- Older run records without `nodeTypes` resume with version 1, the only version that existed when they were written.
- An unknown type or version fails validation with `Unsupported node type: …`.

## Capabilities and grants

Grant fingerprints (B.1) are computed from the capability uses the registry derives from each node's descriptor and parameters:

- folder alias, path and write flag;
- HTTP method, URL and literal origin;
- credential alias.

A descriptor cannot raise its own privileges. Capabilities only describe what a node does; access still needs a grant. A golden test (`tests/registry.rs`) proves that the fingerprints of all three families are byte-identical to those produced before the registry, so no existing grant was invalidated or widened.

## Parameter schemas

`validate` (run on save, import and run) checks every node's parameters against its descriptor. The error context is `Invalid parameters for node <id> (<kind>)`.

Supported keywords:

- `type`, `enum`;
- `minimum`, `maximum`, `exclusiveMinimum`;
- `minLength`, `maxLength`;
- `items`, `maxItems`;
- `properties`, `required`, `additionalProperties: false`.

A string containing an expression (`{{ … }}`) satisfies any schema, because it is only resolved at run time. The resolved values are then checked by the node itself.

## Identical outputs

`tests/golden_outputs.rs` runs the 13 types that existed before Milestone D: data, branching (both ports), delay, failure, approval before and after, files through a folder grant, and HTTP through an origin grant. It compares status, output and error for every node with `tests/fixtures/node-outputs.json`. That fixture was recorded by running the same test file against the pre-registry engine (main at `0560abd`). The Milestone D types are appended to the registry and tested in `tests/control_flow.rs` and `tests/waits.rs`; `tests/examples.rs` checks the shipped examples against outputs recorded before D.

## Inspecting the registry

```sh
n3n nodes list                 # type ids, titles, categories, ports, capabilities
n3n nodes describe http.request@1   # full descriptor including parameter and output schemas
n3n nodes docs                 # Markdown reference generated from the descriptors
```

The generated reference is committed as [node-reference.md](node-reference.md). `tests/registry.rs` fails if it is stale.

The desktop loads the same catalogue (`node_catalog`). Types without a hand-written form get a form generated from their parameter schema.
