# Rust migration status — 0.2.0-dev.1

The Python/Electron results are historical. Do not combine their test count, integrations or package evidence with this implementation.

| Area | State | Evidence / limitation |
|---|---|---|
| Reusable Rust core, Clap CLI, Tokio | Implemented and tested | Native build and 25 tests pass |
| SQLite workflows, versions and runs | Implemented and tested | Native persistence tests |
| Graph ordering, branching, mapping, retry and deadline | Implemented and tested | Native regression tests |
| Background interval scheduler | Implemented and tested | Single-instance lock and scheduler test |
| React/TypeScript/React Flow editor | Implemented and tested | TypeScript/Vite build; desktop loads graph and executes via UI |
| Tauri native desktop | Implemented but not fully tested | Fedora debug compile and native-window IPC/workflow execution test passed |
| Cancellation | Implemented and tested | Cross-client request interrupts async delay, atomic terminal state, CLI and desktop cancel waiting runs; cooperative, not rollback |
| Approval | Implemented and tested | Saved snapshot, atomic claim, completed-node preservation; CLI and desktop controls |
| Declarative plugins | Implemented and tested | Install/update/remove, parameter defaults, immutable execution snapshots; native tests |
| Executable language adapters | Not implemented | No untrusted host code enabled |
| Scoped filesystem | Implemented and tested | Explicit definition-bound grants; real create/read/list/mkdir operations and boundary tests |
| Credentials, network/process integrations | Not implemented | No Rust adapters yet |
| PostgreSQL/distributed workers | Not implemented | SQLite only |
| AI, browser, media, hardware integrations | Not implemented | No Rust adapters yet |
| Native desktop OS automation | Not implemented | Platform APIs require separate authorized adapters |
| Linux/Windows/macOS CI and packages | Implemented but not fully tested | Native Linux DEB/RPM/AppImage built; macOS Intel/ARM jobs passed; corrected Windows/Linux CI pending |
| Signing/notarization | Blocked by external dependency | No signing credentials supplied |

Current known limits: no cancellation or general failure resumption, no durable distributed job queue, no crash replay, no secret vault, no subworkflows, no direct filesystem integrations. Scheduled runs execute sequentially in the background service. Concurrent manual runs through different clients are not centrally rate-limited. Editor retry/conditional-port controls and advanced debugging are not yet exposed. Workflow/node extension metadata and editor settings/retry policies are preserved; unknown fields do not imply implemented behavior. Do not import production workflows without reviewing the exported result.

Platform scope: Linux Fedora is the available local environment. Ubuntu, Windows and macOS require actual hosted build/test evidence before verified support claims. Installer generation is not equivalent to installation and launch testing.

Installer metadata uses 0.2.0 because the RPM packager rejects SemVer hyphens. The RPM release is 0.dev.1; all artifacts remain development previews corresponding to source version 0.2.0-dev.1. This does not establish a stable release.

Hosted evidence for cda5efa: [macOS Intel](https://github.com/Truth-Within/nodin/actions/runs/42588035724/job/129062492008) and [Apple Silicon](https://github.com/Truth-Within/nodin/actions/runs/42588035724/job/129062491963) completed native tests, CLI execution and package builds successfully. GUI launch and installer interaction on macOS were not exercised. Windows compiled the native desktop but MSI rejected the nonnumeric prerelease; version metadata is being corrected. Linux RPM also rejected the hyphenated prerelease. Checks remain unmerged until corrected builds pass.

The local release benchmark ran 100 persisted workflows mapping 1000 JSON items each: mean 3.82 ms, p95 5.16 ms. This includes SQLite checkpoints on this Fedora machine and is not a comparison with other engines or a capacity guarantee. Reproduce with `cargo run --release -p nodin-core --example benchmark`.

Local package evidence: `tauri-packages.txt` records successful native DEB/RPM/AppImage production. `packaged-launch.json` separately records process-launch smoke checks; it does not establish package-manager installation or full packaged UI interaction. Dependency metadata covers 532 lockfile entries, with 124 not fully inspected locally; this is a declared inventory gap, not a completed license/security audit.

## Execution-control follow-up

Branch `feature/native-execution-controls` adds `n3n engine stop`, `workflow unschedule`, `runs get` and `runs approve`. Stop is graceful: it stops dispatching new scheduled work after the current execution finishes; it does not kill a running workflow. Approval always uses the saved execution snapshot and its original input, not a newly edited workflow. An atomic SQLite claim prevents duplicate concurrent approval. Completed nodes are retained. Historical runs without snapshots cannot resume.

The desktop exposes an explicit Approve and resume button alongside the inspectable run history. This is not a grant of host permissions. General failure recovery, cancellation and OS permissions remain separate unfinished work.

The control follow-up passes 13 native tests locally (10 engine and 3 native CLI tests), including an actual detached service lifecycle. The native Tauri window also passes the approval-button and timeout-preservation checks. These source changes are newer than the initial local release artifacts; use artifact PROVENANCE.json and the CI run commit to identify exactly what a package contains.
