# Rust migration status — 0.2.0-dev.1

The Python/Electron results are historical. Do not combine their test count, integrations or package evidence with this implementation.

| Area | State | Evidence / limitation |
|---|---|---|
| Reusable Rust core, Clap CLI, Tokio | Implemented and tested | 40 standard native tests and 2 explicit native-store tests pass locally (Ubuntu 24.04); 11 frontend unit tests |
| SQLite workflows, versions and runs | Implemented and tested | Native persistence tests |
| Graph ordering, branching, mapping, retry and deadline | Implemented and tested | Native regression tests |
| Background interval scheduler | Implemented and tested | Single-instance lock and scheduler test |
| React/TypeScript/React Flow editor | Implemented and tested | TypeScript/Vite build; 22-check native desktop smoke covers IF/ELSE ports, typed forms, retry/timeout, validation before save, unsaved-change prompts, deletion and the execution inspector (docs/desktop/editor.md) |
| Workflow deletion | Implemented and tested | Transactional removal of definition, versions, schedule and grants; execution history retained; refused while runs wait or are live (docs/workflow-engine/deletion-policy.md) |
| Tauri native desktop | Implemented but not fully tested | Fedora debug compile and native-window IPC/workflow execution test passed |
| Cancellation | Implemented and tested | Cross-client request interrupts async delay, atomic terminal state, CLI and desktop cancel waiting runs; cooperative, not rollback |
| Reviewed failure/crash recovery | Implemented and tested | Real terminated CLI recovery, completed file preservation, active-client exclusion and native desktop review/confirmation |
| Approval | Implemented and tested | Saved snapshot, atomic claim, completed-node preservation; CLI and desktop controls |
| Declarative plugins | Implemented and tested | Install/update/remove, parameter defaults, immutable execution snapshots. Schema-2 manifests install only as ed25519-signed packages from a locally trusted key; plugin and key revocation are checked at install, catalogue, run, approve and resume (Milestone C, docs/plugin-sdk/README.md) |
| Executable language adapters | Not implemented | No untrusted host code enabled. wasmtime chosen for Milestone I after a measured spike (docs/architecture/wasm-runtime-spike.md) |
| Scoped filesystem | Implemented and tested | Explicit definition-bound grants; real create/read/list/mkdir operations and boundary tests |
| Scoped HTTP requests | Implemented and tested | Real TCP and native desktop grant/request/revoke tests; bearer authentication with separate credential grants |
| Native credentials | Implemented but not fully tested | Fedora real OS-store, authenticated HTTP/redaction, replacement failure and CLI tests; native desktop storage/grant/revoke passed. Windows/macOS store runtime not verified; no encrypted fallback |
| Process integrations | Not implemented | No Rust adapter yet |
| PostgreSQL/distributed workers | Not implemented | SQLite only |
| AI, browser, media, hardware integrations | Not implemented | No Rust adapters yet |
| Native desktop OS automation | Not implemented | Platform APIs require separate authorized adapters |
| Linux/Windows/macOS CI and packages | Implemented but not fully tested | Execution controls, plugins, cancellation, filesystem and HTTP (9e6b4a6) passed all four hosted targets. Credentials, recovery and Milestone A (4d67b0c, run 50397763467) passed all four hosted targets. Ubuntu 24.04 local desktop smoke and DEB install pass (evidence/milestone-a-validation.txt) |
| Signing/notarization | Blocked by external dependency | No signing credentials supplied |
| Node registry and versioned types | Implemented and tested | One descriptor per type drives validation, dispatch, grant capabilities, parameter schemas and the catalogue; runs pin `type@version` (docs/workflow-engine/node-registry.md) |
| Portable export format | Implemented and tested | Envelope v1 with required types/plugins and credential aliases only; imports never grant (docs/workflow-engine/portable-format.md) |
| Supply-chain controls | Implemented, CI not yet run | cargo-deny (sources, licences, wildcards), pin check and per-target CycloneDX SBOMs (docs/development/supply-chain.md); verified locally; hosted runs blocked by GitHub billing on 2026-12-19 |
| Dependency security audit | Implemented and tested | `npm audit` (all platform jobs) and `cargo audit` (`security-audit.yml`, also weekly) run in CI; 0 vulnerabilities; 6 informational RustSec warnings listed below and in security-audit.md |

Current known limits: no durable distributed job queue, no automatic crash replay, no portable encrypted secret fallback. Sub-workflows, loops, switch, merge, error outputs and durable waits exist since Milestone D; waits resume explicitly until the H1 timer service. Scheduled runs execute sequentially in the background service. Concurrent manual runs through different clients are not centrally rate-limited. Editor retry, timeout and conditional-port controls are exposed (Milestone B); advanced debugging (breakpoints, step execution), undo/redo and a window-close unsaved-change prompt are not. Workflow/node extension metadata and editor settings/retry policies are preserved; unknown fields do not imply implemented behavior. Do not import production workflows without reviewing the exported result.

Platform scope: Linux Fedora is the available local environment. Ubuntu, Windows and macOS require actual hosted build/test evidence before verified support claims. Installer generation is not equivalent to installation and launch testing.

Installer metadata uses 0.2.0 because the RPM packager rejects SemVer hyphens. The RPM release is 0.dev.1; all artifacts remain development previews corresponding to source version 0.2.0-dev.1. This does not establish a stable release.

Hosted history: the initial installer-version failures were fixed. PR #2 at 37351af, PR #3 at d90cfb7 and PR #4 at 9a5c641 passed Ubuntu x64, Windows x64, macOS Intel and Apple Silicon native tests, CLI execution and package builds before merging. Windows detached-process capture handling was fixed after a genuine stalled lifecycle test. Desktop interaction and installer installation on Windows/macOS remain unverified. Filesystem 6e6fa4c and HTTP 9e6b4a6 also passed all four hosted targets.

The local release benchmark ran 100 persisted workflows mapping 1000 JSON items each: mean 3.82 ms, p95 5.16 ms. This includes SQLite checkpoints on this Fedora machine and is not a comparison with other engines or a capacity guarantee. Reproduce with `cargo run --release -p nodin-core --example benchmark`.

Local package evidence: `tauri-packages.txt` records successful native DEB/RPM/AppImage production. `packaged-launch.json` separately records process-launch smoke checks; it does not establish package-manager installation or full packaged UI interaction. Dependency metadata covers 670 lockfile entries; after `cargo fetch --locked` all license metadata was read from locally cached sources (2026-12-18). This is an inventory, not a completed legal or security audit.

## Execution-control follow-up

Branch `feature/native-execution-controls` adds `n3n engine stop`, `workflow unschedule`, `runs get` and `runs approve`. Stop is graceful: it stops dispatching new scheduled work after the current execution finishes; it does not kill a running workflow. Approval always uses the saved execution snapshot and its original input, not a newly edited workflow. An atomic SQLite claim prevents duplicate concurrent approval. Completed nodes are retained. Historical runs without snapshots cannot resume.

The desktop exposes an explicit Approve and resume button alongside the inspectable run history. This is not a grant of host permissions. Cancellation now has separate native CLI and desktop controls. Folder permissions are explicit local grants; broader OS automation permissions remain unimplemented.

The control follow-up passes 13 native tests locally (10 engine and 3 native CLI tests), including an actual detached service lifecycle. The native Tauri window also passes the approval-button and timeout-preservation checks. These source changes are newer than the initial local release artifacts; use artifact PROVENANCE.json and the CI run commit to identify exactly what a package contains.

## Dependency audit — 2026-12-18

Milestone A upgraded Vite to 8.4.4 (GHSA-p4f5-76q4-ffq7), serde_json to 1.0.157, url to 2.5.9, cookie to 0.18.4 and rusqlite to 0.41.1 (bundled SQLite 3.54.1, RUSTSEC-2026-0459). `npm audit` and `cargo audit` report no vulnerabilities. Remaining informational RustSec warnings: `glib` 0.18.5 (unsound iterator, RUSTSEC-2024-0429) and `proc-macro-error` (unmaintained) come from Tauri's GTK3 stack and require an upstream Tauri migration. `chrono` (unmaintained) reaches nodin through Tauri's build tooling (serde_with → tauri-utils). `zbus_names`, `zvariant` and `zvariant_derive` (unmaintained) are used at runtime by the Linux Secret Service credential backend (keyring 3.6.3 → secret-service 4 → zbus 4); keyring 4.x would remove them but is a separate API migration. Correction: an earlier Milestone A note said these four crates were in no compiled graph. That came from a faulty `cargo tree` query, and cargo-audit's dependency trees show otherwise. CI enforces both audits: `npm audit` in every platform job and `cargo audit` in the `security-audit.yml` workflow (vulnerabilities fail; warnings stay visible). See docs/development/security-audit.md.

## Milestone B: editor completeness — 2026-12-19

Branch `feature/editor-completeness`. The editor was split into components without behaviour change, then gained labelled `logic.if` outputs, typed node forms (Advanced JSON kept), retry and workflow-timeout controls, engine validation before save (new read-only `validate` IPC), unsaved-change protection, confirmed workflow deletion (new engine `delete_workflow`, CLI `workflow delete --yes`, `delete` IPC) and a tabbed execution inspector (new read-only `run_get` IPC) with canvas status colouring. No engine rule is duplicated in the frontend. Local validation: see evidence/milestone-b-validation.txt. Not in scope: unified node registry, keyring 4, new node types, undo/redo, string expressions.

## Milestone B.1: stabilisation — 2026-12-19

Schema 7 (`SCHEMA_VERSION`), version gate, pre-migration backup and transactional migrations; capability-bound grants with several grants per workflow and an append-only audit log; `n3n doctor` integrity checks; native Rust-owned confirmations for granting and deleting in the desktop; close guard; focus trap; live refresh; desktop smoke in CI on Linux, Windows and macOS. Details: [access grants](../workflow-engine/grants.md). Evidence: evidence/milestone-b1-validation.txt.

## Milestone C: platform foundations — 2026-12-19

Branch `feature/c-registry`.

- **Node registry (ADR-001):** descriptors and handlers replace the hard-coded type list and dispatch. Runs pin `type@version`. Parameter schemas are enforced on save. Grant fingerprints are byte-identical to before (golden test).
- **Signed plugin packages, trust store and revocation (ADR-015):** schema 8 adds `plugins.signer`, `plugins.signature`, `plugin_trust` and `plugin_revocations`. Migration is transactional and takes a backup first.
- **Portable export format v1 (ADR-017).**
- **Scoped desktop IPC (ADR-006):** the generic `engine_call` command is removed, so the webview can only call one named command per operation. The desktop smoke test proves the old entry points are unreachable.
- **Schema-generated node forms** and plugin trust labels in the editor.
- **Supply-chain controls (ADR-023).**
- **WASM runtime decision record (ADR-002).**

Evidence: evidence/milestone-c-validation.txt.

Not in scope:

- executable plugins (Milestone I);
- a hosted registry;
- SDK publication, which waits on ADR-022, the owner's licensing decision.

## Milestone D: control flow, expressions and waits — 2026-12-19

Branch `feature/d-expressions` (depends on PR #12).

- **Expression language 2** (ADR-007, docs/workflow-engine/expressions.md):
  - pure and bounded; opt-in per workflow, and the default for new desktop workflows;
  - language 1 unchanged;
  - runs pin the language.
- **Control flow** (docs/workflow-engine/control-flow.md):
  - conditions with operators and groups, switch, merge, bounded loops (resume mid-loop), version-pinned sub-workflows (own grants), variables;
  - an error output on every node, permanent and retryable classification, node timeouts, a workflow error handler.
- **Durable waits** (ADR-010) persist and survive restarts. They resume by wait id or by a hashed single-use token; there is no automatic timing before H1.

Follow-ups recorded for later milestones:
- strict expressions become the default for new workflows in the next minor release (ADR-007 migration);
- constant-cost checkpoints, so large loops stop rewriting the whole record (LF-3, H1);
- the timer service for due waits (H1);
- event sources for event waits (E).

Local validation: evidence/milestone-d-validation.txt. Hosted CI is blocked by GitHub billing.
