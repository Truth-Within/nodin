# nodin
**The Knot Tied Inside.**

nodin is the independent local-first automation product of **NodusWithin**. **n3n** is its native CLI. The project is migrating to the required Rust/Tokio/Clap and Tauri/React/TypeScript architecture. This is an incomplete development preview, not a production release or an n8n affiliate.

## Native development
Install stable Rust and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). Node.js 24 is a frontend build dependency only.

```sh
cargo test -p nodin-core -p n3n
cargo build --release -p n3n
./target/release/n3n doctor
./target/release/n3n workflow import examples/rust-hello.json
./target/release/n3n workflow run rust-hello
npm ci
npm run dev
```

Windows uses `target\release\n3n.exe`. The packaged CLI requires no Node.js or Python. `NODIN_HOME` or `n3n --home PATH` selects isolated state. Rust uses `nodin-rust.sqlite`; the prototype database is not modified. CLI and Tauri call the same engine library and persist to the same database.

## Current migration scope
The Rust implementation includes graph validation, persistent definitions/versions/runs, reference lookup, data mapping, branching, retry, timeouts, approval checkpoints with explicit resumption and an interval scheduler. The editor supports draggable/connected nodes, labelled `logic.if` true/false outputs, typed node forms with an Advanced JSON fallback, retry and timeout controls, engine validation before save, unsaved-change protection, safe deletion, an execution inspector and light/dark themes; see the [desktop editor guide](docs/desktop/editor.md). See `docs/development/RUST-STATUS.md` for verification and limitations; previous prototype tests must not be counted as Rust tests.

```sh
n3n workflow list
n3n workflow export rust-hello
n3n workflow validate rust-hello
n3n workflow schedule rust-hello --every 60
n3n up --detach
n3n runs
n3n runs get EXECUTION_ID
n3n runs approve EXECUTION_ID
n3n engine stop
n3n workflow unschedule rust-hello
n3n workflow delete rust-hello --yes
n3n integrations list
n3n runs cancel RUN_ID
n3n plugins list
n3n nodes list
n3n nodes describe http.request
n3n nodes docs
n3n trust list
```

Declarative data plugins can be validated, installed, updated explicitly and removed through the native CLI or desktop; schema-2 plugins install only as ed25519-signed packages from a publisher key you trust, and plugins or keys can be revoked. See [Plugin SDK](docs/plugin-sdk/README.md). Every node type comes from one registry with versioned types and parameter schemas (`n3n nodes list`, [node registry](docs/workflow-engine/node-registry.md)); exports use a portable envelope that carries credential aliases but never secrets or grants ([portable format](docs/workflow-engine/portable-format.md)). Executable adapters are not implemented. Scoped filesystem nodes require explicit folder grants; see [filesystem integration](docs/integrations/filesystem.md). Grants are bound to what the workflow's nodes access, so layout edits keep them and access changes need review; every grant, credential, plugin and deletion event is recorded in an append-only audit log ([access grants](docs/workflow-engine/grants.md)). HTTP and native credential access require separate explicit grants; command execution is not implemented yet. Deleting a workflow removes its versions, schedule and grants but keeps execution history; see the [deletion policy](docs/workflow-engine/deletion-policy.md).

## Builds and compatibility
`npm run desktop:build` builds Tauri native bundles. GitHub Actions defines Ubuntu x64, Windows x64, macOS Intel and Apple Silicon builds, engine tests and CLI runtime checks. A configured matrix is not evidence of passing builds. Linux RPM/DEB/AppImage, Windows EXE/MSI and macOS APP/DMG are target formats. Signing credentials have not been supplied; developer packages must not be called signed releases or notarized macOS distributions.

The Python/Electron prototype is archived in `legacy/python-electron` and Git commit `57fb7c1`. Old installers in the local release directory are prototype artifacts, not Rust releases. No n8n source/assets are incorporated. No public package namespace or nodin.dev ownership is claimed.

Scoped HTTP requests are available through the shared Rust engine with explicit origin/method grants. See [HTTP integration](docs/integrations/http.md) for usage and limitations. Bearer authentication uses the [native credential store](docs/integrations/credentials.md); OAuth and an encrypted portable fallback remain unimplemented.

Interrupted and failed runs support [reviewed recovery](docs/workflow-engine/recovery.md). Completed checkpoints are preserved; uncertain external effects require explicit acknowledgement before retrying.
