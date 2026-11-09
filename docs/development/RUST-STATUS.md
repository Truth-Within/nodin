# Rust migration status — 0.2.0-dev.1

The Python/Electron results are historical. Do not combine their test count, integrations or package evidence with this implementation.

| Area | State | Evidence / limitation |
|---|---|---|
| Reusable Rust core, Clap CLI, Tokio | Implemented and tested | Native build and seven tests pass |
| SQLite workflows, versions and runs | Implemented and tested | Native persistence tests |
| Graph ordering, branching, mapping, retry and deadline | Implemented and tested | Native regression tests |
| Background interval scheduler | Implemented and tested | Single-instance lock and scheduler test |
| React/TypeScript/React Flow editor | Implemented and tested | TypeScript/Vite build; desktop loads graph and executes via UI |
| Tauri native desktop | Implemented but not fully tested | Fedora debug compile and native-window IPC/workflow execution test passed |
| Approval | Partially implemented | Pauses only, resumption not yet ported |
| Plugins and language-neutral adapters | Not implemented | Empty registry; no untrusted host code enabled |
| Credentials, filesystem/network/process integrations | Not implemented | Prototype capabilities not yet ported |
| PostgreSQL/distributed workers | Not implemented | SQLite only |
| AI, browser, media, hardware integrations | Not implemented | No Rust adapters yet |
| Native desktop OS automation | Not implemented | Platform APIs require separate authorized adapters |
| Linux/Windows/macOS CI and packages | Implemented but not fully tested | Configuration exists; hosted outcomes pending |
| Signing/notarization | Blocked by external dependency | No signing credentials supplied |

Current known limits: no cancellation/resumption, no durable distributed job queue, no crash replay, no secret vault, no subworkflows, no direct filesystem integrations. Scheduled runs execute sequentially in the background service. Concurrent manual runs through different clients are not centrally rate-limited. Editor retry/conditional-port controls and advanced debugging are not yet exposed. Imported fields outside the supported Rust contract are not preserved. Do not import production workflows without reviewing the exported result.

Platform scope: Linux Fedora is the available local environment. Ubuntu, Windows and macOS require actual hosted build/test evidence before verified support claims. Installer generation is not equivalent to installation and launch testing.
