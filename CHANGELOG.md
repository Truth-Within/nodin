# Changelog

All versions are development previews. Nothing here is a stable or signed release.

## Unreleased — 0.2.0-dev.1 (Rust native architecture)

### Security
- Expressions cannot perform I/O or read the clock, randomness or credentials, and every evaluation is bounded (100,000 steps, 250 ms, depth 64, 1 MiB strings, 100,000 items). A property-test suite runs 10,000 generated cases per test. Loop results kept in a run are capped at 16 MiB. Sub-workflows never inherit the caller's grants. Wait tokens are 256-bit, single-use and never stored in plain text.
- Signed plugin packages (schema 8, ADR-015): schema-2 manifests install only from ed25519-signed packages whose key is in the local trust store; `n3n plugins keygen|sign|revoke|unrevoke|revocations` and `n3n trust list|add|remove|revoke|unrevoke`. Revoked or untrusted plugins are blocked at install, in the catalogue, and before run, approval and resume change any state.
- Unsigned plugin manifests are a development mode (DE-3): `n3n plugins install` needs `--allow-unsigned` and the desktop asks for native confirmation. Already-installed unsigned plugins keep working.
- Scoped desktop IPC (ADR-006 complete): the generic `engine_call` command is removed; the webview calls one named command per operation, and plugin removal now needs native confirmation.
- Supply-chain controls (ADR-023): `cargo deny` (crate sources, licence allowlist, wildcards), `scripts/check_pins.py` (exact npm pins, registry-only lockfile with integrity hashes, crates.io-only Cargo.lock, published actions) and per-target CycloneDX SBOM artifacts. See docs/development/supply-chain.md.
- RUSTSEC-2026-0620 (curve25519-dalek 4.1.3) avoided by building plugin signing on ed25519-dalek 3 / curve25519-dalek 5.1; it never reached a release.
- Capability-bound grants (schema 7, ADR-005): a workflow can hold several folder, HTTP and credential grants. Each is bound to a fingerprint of the node uses that need it, so layout and label edits keep it valid while access changes need review. The migration from schema 6 keeps every scope identical and never widens access.
- Granting access, deleting a workflow and deleting a credential in the desktop now require a native confirmation owned by Rust; folders come from the native picker, not from web-view input (ADR-006, first step). The corresponding methods were removed from the generic `engine_call` bridge.
- Database schema gate (ADR-013): a database from a newer schema is refused before any write; older databases are backed up with `VACUUM INTO` and migrated in one transaction.
- Append-only audit log for grant, credential, plugin and deletion events (`n3n permissions audit`).
- Upgraded Vite to 8.4.4 (GHSA-p4f5-76q4-ffq7, dev-server remote code execution in 8.3.0–8.3.6). `npm audit` reports no vulnerabilities.
- Patched Rust advisories: serde_json 1.0.157 (RUSTSEC-2026-0649/0650/0659), url 2.5.9 (RUSTSEC-2026-0592), cookie 0.18.4 (RUSTSEC-2026-0594) and rusqlite 0.41.1 bundling SQLite 3.54.1 (RUSTSEC-2026-0459). `cargo audit` reports no vulnerabilities.
- Added the `cargo audit` CI workflow (`security-audit.yml`, pushes, pull requests and weekly). It fails on RustSec vulnerabilities and keeps informational warnings visible. Policy: `docs/development/security-audit.md`.

### Added
- Milestone D control flow (docs/workflow-engine/control-flow.md):
  - `logic.if@2` with operators and nested and/or groups;
  - `logic.switch@1` with one output per case;
  - `flow.merge@1` (append, waitAll, first, byKey);
  - bounded `flow.loop@1`, which resumes from the iteration that stopped and scopes approvals per iteration;
  - version-pinned `flow.subworkflow@1`, which uses the child's own grants;
  - `data.setVariable@1`;
  - an `error` output on every node;
  - permanent and retryable error classification;
  - per-node timeouts;
  - `settings.errorWorkflow`.
- Expression language 2 (ADR-007, docs/workflow-engine/expressions.md):
  - opt in with `settings.expressionLanguage: 2`; new desktop workflows default to it;
  - interpolation, operators and 39 pure functions;
  - step, time, depth and size limits;
  - strict mode;
  - syntax checked on save;
  - `n3n expr eval`.

  Language 1 workflows behave exactly as before, and the shipped examples give identical results (`tests/examples.rs`).
- Durable waits (ADR-010): `flow.wait@1` persists `waiting_timer`/`waiting_event` state and survives restarts. It resumes once by wait id (`n3n runs resume-wait`, desktop **Resume wait**) or by a single-use token stored only as a SHA-256 hash (`n3n runs resume-token`). Automatic timing arrives with H1.
- Desktop:
  - control-flow forms, dynamic case and error outputs, node timeout, expression preview, wait resume;
  - the node library lists later versions as `kind@version`;
  - the desktop smoke suite has 38 checks.
- Node registry (ADR-001): descriptors with capabilities, ports, parameter and output schemas, and handlers replace the hard-coded type list. Types are versioned (`kind@version`, unversioned means `@1`) and runs pin the version of every node. Parameter schemas are enforced on save. `n3n nodes list|describe` (docs/workflow-engine/node-registry.md).
- Runs pin the expression-language version next to node-type pins and refuse to continue when it is newer than the engine supports (DE-2). A golden test proves all 13 built-in types give the same outputs as the pre-registry engine (DE-1). `n3n nodes docs` generates the committed node reference.
- Portable workflow export format v1 (ADR-017) with required node types and plugins and credential aliases; imports refuse newer formats and missing plugins and never grant access (docs/workflow-engine/portable-format.md).
- Desktop forms generated from node parameter schemas; plugin trust labels; the desktop smoke suite has 33 checks.
- WASM runtime decision record from a measured wasmtime spike (docs/architecture/wasm-runtime-spike.md).
- Milestone B.1 stabilisation: several grants per workflow with folder aliases (`--alias`, node parameter `folder`); `n3n permissions grants|revoke GRANT_ID|audit`; `n3n doctor` checks database integrity, schema version, journal mode, grants needing review, runs marked running and credential-store reachability; desktop close guard for unsaved edits and active runs; confirmation before deleting connected nodes; focus-trapped dialogs; live execution refresh; grant state shown in the desktop (docs/workflow-engine/grants.md).
- The desktop smoke suite (29 checks) and desktop clippy run in CI on Linux, Windows and macOS (ADR-020).
- Workflow deletion: transactional `Engine::delete_workflow`, `n3n workflow delete ID --yes` and a confirmed desktop Delete. Versions, schedule and grants are removed; execution history is kept (docs/workflow-engine/deletion-policy.md).
- Desktop editor completeness: labelled `logic.if` true/false outputs, typed node forms with Advanced JSON fallback, retry and workflow-timeout controls, engine validation before save, unsaved-change protection, and a tabbed execution inspector with read-only run details and canvas status colours (docs/desktop/editor.md).
- Frontend unit tests (`npm run test:ui`) in CI.
- Reviewed recovery of failed, timed-out and interrupted executions (`n3n runs resume ID --acknowledge-side-effects`, desktop review panel), per-run OS file locks and bounded recovery audit history. (PR #8)
- Native OS credential store (Secret Service, Credential Manager, Keychain) for bearer tokens, with definition-bound credential grants, hidden CLI input and desktop management. (PR #7)
- `http.request` node with definition-bound origin/method grants, Rustls, no redirects/proxies/automatic retries, and 1 MiB request/response bounds. (PR #6)
- Scoped filesystem nodes `file.read/create/list/mkdir` using cap-std directory capabilities and explicit, revocable folder grants. (PR #5)
- Durable cross-client cooperative cancellation (`n3n runs cancel`, desktop Cancel). (PR #4)
- Declarative data-only plugin SDK with install/update/remove through CLI and desktop. (PR #3)
- Approval resumption from immutable snapshots, graceful background-service stop, `workflow unschedule`, `runs get/approve`. (PR #2)
- Shared Rust engine (`nodin-core`), Clap CLI `n3n`, Tokio interval scheduler, bundled SQLite persistence and Tauri/React/React Flow desktop editor. (PR #1)
- Four-target GitHub Actions validation and development packages (Linux x64, Windows x64, macOS Intel and Apple Silicon).

### Changed
- ADR-002 superseded the Python/Electron prototype. The prototype is archived in `legacy/python-electron` and commit `57fb7c1`.
- Linux CI installs desktop prerequisites from Ubuntu's canonical HTTPS archive with bounded timeouts.

### Removed
- Root `n3n.spec`, an obsolete generated PyInstaller spec from the prototype (preserved in Git history).

See `docs/development/RUST-STATUS.md` for verified scope and limitations, and `docs/development/MILESTONES.md` for evidence.

## 0.1.0-dev.1 — Python/Electron prototype (archived)
- Established project identity, private repository, licensing decision and environment record.
- Added a durable local engine, authenticated API, n3n commands and Electron graph editor.
- Added permission-gated integrations, encrypted credential storage and data-only plugin manifests.
- Added 24 executable prototype tests. These do not count toward the Rust implementation.
