# Changelog

All versions are development previews. Nothing here is a stable or signed release.

## Unreleased — 0.2.0-dev.1 (Rust native architecture)

### Security
- Upgraded Vite to 8.4.4 (GHSA-p4f5-76q4-ffq7, dev-server remote code execution in 8.3.0–8.3.6). `npm audit` reports no vulnerabilities.
- Patched Rust advisories: serde_json 1.0.157 (RUSTSEC-2026-0649/0650/0659), url 2.5.9 (RUSTSEC-2026-0592), cookie 0.18.4 (RUSTSEC-2026-0594) and rusqlite 0.41.1 bundling SQLite 3.54.1 (RUSTSEC-2026-0459). `cargo audit` reports no vulnerabilities.
- Added the `cargo audit` CI workflow (`security-audit.yml`, pushes, pull requests and weekly). It fails on RustSec vulnerabilities and keeps informational warnings visible. Policy: `docs/development/security-audit.md`.

### Added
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
