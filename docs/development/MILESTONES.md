# Development record

## Repository bootstrap
- Private Truth-Within/nodin created in the authenticated account.
- SSH authenticated as Truth-Within.
- Initial main commit f29a561 pushed successfully.
- Naming, licensing decision and environment preflight recorded.

## Local automation vertical slice
- Branch: feature/local-automation-core.
- Original Python engine, local API and n3n CLI; Electron desktop and interactive graph editor.
- 24 automated tests passed, including actual file writes, organizer moves, local HTTP, FFmpeg encoding, permission denial, retry recovery, CLI restart persistence and independent background schedules.
- Desktop launched on Fedora and reported 3 loaded nodes, 22 library entries and no renderer toast errors.
- Tests: docs/development/evidence/engine-tests.txt.
- Packaging and deeper UI interaction validation are in progress.
- This milestone does not establish Windows support or production readiness.

## Rust-first migration
- User directive supersedes the Python/Electron architecture; archived prototype commit 57fb7c1 pushed successfully.
- Shared Rust engine, Clap native CLI, Tokio scheduler, SQLite and Tauri/React/TypeScript desktop implemented.
- Seven native tests pass. Rust Clippy passes with warnings denied. TypeScript/Vite build passes.
- Native Fedora Tauri window loaded a CLI-created graph, executed it through the UI and persisted a successful result visible to the CLI. Evidence: tauri-runtime.json.
- Four-target GitHub Actions configuration added; remote runtime/build results pending.
- This migration has fewer integrations than the archived prototype; the status matrix explicitly tracks that gap.

## Native execution controls
- Separate feature branch `feature/native-execution-controls`.
- Explicit approval resumption from immutable workflow/input snapshot, durable approval trace, atomic multi-client claim.
- Graceful detached service stop and schedule removal.
- Workflow/node metadata and editor timeout/retry preservation.
- Follow-up validation is recorded in rust-controls-tests.txt and tauri-controls-runtime.json, separately from the initial seven-test milestone.
- Baseline native package smoke checks are in packaged-launch.json; they prove processes started, not full installer interaction.

- Control follow-up evidence: 13 native tests pass; native desktop approval/metadata smoke passes. Baseline commit 3c695c8 passed all four hosted platforms; release-archive follow-up 37d7f4d is being checked separately.

## User installation and Windows formatting repair — 2026-11-10

PR #1 merged into main as f4c63791a23acc0f08063287223fb36bc2ec8600 after all four hosted checks passed. PR #2 carries execution controls at ef4e782; Ubuntu and both macOS targets passed, while Windows stopped at Prettier before native tests. All five frontend files were flagged only on Windows. Added explicit LF checkout attributes so formatting is consistent across platforms; hosted verification of the repair remains pending.

Built DEB, RPM and AppImage for ef4e782 (controls-packages.txt). Added a non-overwriting Linux user installer, validated its desktop entry, verified repeat installation is refused, installed under ~/.local and ran rust-hello through the installed native CLI successfully. Installed desktop stayed alive for the bounded eight-second launch check with no error output. See user-install.json; this is not a new interactive GUI test. Updated installation/uninstallation instructions and dependency notices (533 entries; 124 uncached dependencies remain uninspected).

## Native declarative plugin SDK — 2026-11-10

Branch: feature/native-plugin-sdk, based on the execution-control branch. Shared Rust plugin module validates and persists data-only manifests; native CLI and Tauri expose install, explicit update, list and removal. Editor refreshes its library and includes manifest controls. Execution snapshots pin effective plugin definitions across approval pauses. No host code, filesystem, network or credential permissions are granted.

Validation: 17 native tests pass (10 engine, 3 plugin contract/lifecycle, 4 CLI), Clippy with warnings denied passes, formatting and TypeScript/Vite build pass. A real Fedora Tauri window installed a manifest via its UI, exposed its node, executed it through the Rust engine, then removed it and refreshed the library. Evidence: rust-plugin-tests.txt, tauri-plugin-build.txt, tauri-plugin-runtime.json. SDK guide, schema, example workflow and implementation matrix updated. Executable language adapters remain unimplemented. Hosted validation is pending the milestone push.

### Windows detached-service investigation

The formatting correction passed Windows. The subsequent detached CLI lifecycle test stalled until the hosted job's six-hour timeout; other CLI tests and all three Unix platform jobs passed. The likely cause is capture-pipe handle inheritance across the detached Windows service. The launcher now clears HANDLE_FLAG_INHERIT on its own standard handles before spawning the service with explicit log handles. This follows the Windows SetHandleInformation contract and addresses Rust's documented inherited-handle issue (https://github.com/rust-lang/rust/issues/161158; https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-sethandleinformation). Native Windows validation remains required before treating this diagnosis as confirmed. Added lifecycle stage diagnostics, a ten-minute test-step deadline and a 45-minute job deadline so future hangs are bounded.

## Native cancellation — 2026-11-10

Branch feature/native-cancellation. Added persisted cancellation requests, migration 3, cross-client cancellation polling and atomic terminal-state resolution. Waiting approvals cancel immediately and cannot resume. Native `n3n runs cancel ID` and desktop Cancel controls use the shared engine. Cancellation is cooperative: it interrupts async waits, does not preempt synchronous work and does not roll back completed operations. Refresh execution history to expose a currently running job in the desktop.

Twenty native tests pass, including a long delay cancelled by another engine connection, prevention of downstream execution, approval cancellation and CLI exit/status behavior. Clippy and frontend checks pass. Real Fedora Tauri UI cancellation verified persisted cancelled status, alongside plugin install/run/remove and approval regression checks. Evidence: rust-cancellation-tests.txt and tauri-cancellation-runtime.json. Windows detached service repair 37351af separately passed the hosted Windows native tests and packages; Intel macOS remains pending at observation.

## Scoped native filesystem — 2026-11-11

Branch feature/scoped-filesystem. Added file.read/create/list/mkdir using cap-std 4.0.3 directory capabilities. Added SQLite migration 4 and explicit local folder grants bound to the resolved workflow definition. Grants are read-only unless creation is explicitly enabled, revocable, and excluded from portable exports. Existing files are never overwritten. CLI permission commands and desktop folder controls share the engine.

Validation: 25 native tests pass on Fedora, including real CLI file creation, revoked/stale/read-only grant enforcement, Unix symlink escape denial, traversal rejection, size bounds and listing. Frontend build and Clippy pass. Native Tauri test granted a temporary folder through the UI, created desktop-created.txt containing the expected text and revoked access; actual file contents were independently checked. Reports: rust-filesystem-tests.txt, tauri-filesystem-runtime.json, tauri-filesystem-build.txt. SDK/dependency notices and filesystem documentation updated. Windows/macOS checks for this new dependency remain pending. Blocking OS calls cannot be forcibly cancelled; partial writes and lack of rollback are documented. No deletion, overwrite, watcher or move support is claimed.

Execution-control PR #2 passed all four hosted platforms at 37351af and was merged on 2026-11-11. This confirms the Windows detached-service fix on the hosted runner; Windows desktop interaction remains unverified.

## Scoped native HTTP — 2026-11-11

Branch feature/scoped-http. Added reqwest with Rustls and SQLite migration 5. The shared engine, CLI and Tauri expose definition-bound, revocable origin/method grants. Requests support JSON bodies and bounded UTF-8/JSON responses; redirect following, proxies and automatic transport retries are disabled. Credentials and custom headers are deliberately unsupported until secure credential storage exists.

29 native Fedora tests pass, including three real local TCP integration tests for HTTP permission enforcement, POST delivery, redirect refusal and size bounds. TypeScript/Vite build and native Tauri compile check pass. See rust-http-tests.txt and docs/integrations/http.md. Interactive HTTP desktop verification and hosted platform validation remain pending; previous filesystem release artifacts do not contain this change.

Filesystem PR #5 passed all four hosted checks at 6e6fa4c and was merged as 500c887f46aba34a1a76ab0caba346eb2c9f3e36. HTTP dependencies now have a refreshed inventory; uncached dependencies remain explicitly marked uninspected.

HTTP follow-up: commit 9e6b4a6 passed all four hosted native builds/tests/packages. Native Fedora desktop now passes 13 end-to-end checks, including real local HTTP response inspection and grant revocation (tauri-http-runtime.json). Added an isolated reproducible desktop fixture runner. This does not establish Windows/macOS GUI interaction or external authenticated API compatibility.

## Native credential storage and bearer HTTP — 2026-11-11

Branch feature/native-credentials. Migration 6 stores metadata and definition-bound credential grants; secret values live only in the OS credential store. Added native CLI hidden prompt/stdin, explicit replacement/deletion, credential grants, and Tauri management controls. HTTP bearer auth requires both an HTTP grant and credential grant, HTTPS except numeric loopback, and redacts exact echoed tokens before persistence. Replacement uses fresh store entries to preserve old credentials and permissions if SQLite publication fails, then revokes grants atomically. Native API limitations and orphan cleanup risks are documented.

Validation: 30 standard native tests pass, plus two explicitly run real Fedora native-store tests. Live tests cover authenticated local TCP, secret redaction, revoked/stale grants, a forced database failure during replacement, CLI stdin without echo, and native-entry deletion. Native desktop passes 14 checks including real credential storage, clearing the password input, granting and revoking access, with disposable-entry cleanup. Evidence: rust-credentials-tests.txt, native-keystore-tests.txt, tauri-credentials-runtime.json and tauri-credentials-build.txt. Frontend build and Clippy pass. No user account credentials were needed. Windows/macOS native-store runtime, encrypted fallback and OAuth remain unverified/unimplemented as stated in the matrix. Hosted credential builds are pending.

## Reviewed execution recovery — 2026-11-12

Branch feature/execution-recovery. Added per-run native file locks to execution and approval, an explicit recovery operation for failed/timed-out/interrupted runs, immutable snapshot reuse and bounded recovery audit history. CLI requires --acknowledge-side-effects. Desktop presents the run record and a separate review confirmation. Completed nodes are preserved; active and cancelled runs cannot resume. Recovery is local and manual, with external-effect ambiguity documented rather than an exactly-once claim.

Validation: 33 standard native tests pass (two real-store tests remain separately opt-in). A real CLI child is terminated during a delay after creating a file, then another process resumes its checkpoint without repeating file creation. Tests also cover stale snapshots, explicit acknowledgement, active-client exclusion and cancellation. Fedora native desktop passes 15 checks, including recovery review and completion with persisted history. Clippy, formatting and frontend/native build pass. Evidence: rust-recovery-tests.txt, tauri-recovery-runtime.json, tauri-recovery-build.txt. Documentation: docs/workflow-engine/recovery.md. Hosted validation remains pending.

HTTP follow-up 7c6b74b passed Windows and both macOS builds; its Ubuntu job hit the 45-minute deadline during system package downloads, before compilation. A retry was requested on 2026-11-12. No Ubuntu pass is claimed for this follow-up yet.

## Ubuntu package-download repair — 2026-11-12

HTTP follow-up 7c6b74b passed Windows and both macOS targets but Ubuntu stalled in apt downloads from azure.archive.ubuntu.com, before compilation, until the 45-minute job deadline. The credential branch showed the same Ubuntu timeout. Linux CI now uses Ubuntu's canonical HTTPS archive for that mirror, retains existing signing configuration, bounds transport retries/timeouts and limits this prerequisite step to ten minutes. The helper refuses local/non-GitHub use; shell syntax validation passes. Hosted success remains required, and no application test failure is hidden or skipped.

## Milestone A: unblock and land — 2026-12-18 (Claude Code)

Continues feature/execution-recovery after the Codex handover (docs/development/CLAUDE_HANDOVER.md). Security: Vite 8.4.4 resolves the critical dev-server advisory GHSA-p4f5-76q4-ffq7. Rust advisories published after the last Codex validation were patched (serde_json, url, cookie, rusqlite/SQLite 3.54.1). The SQLite upgrade needed no source change, and a state database written by the previous build was read and executed by the new one. `npm audit` and `cargo audit` report zero vulnerabilities. Cleanup: HTTP, credential and recovery evidence moved into docs/development/evidence/; CHANGELOG rewritten for the Rust milestones; the unreferenced generated root n3n.spec from the prototype was removed.

Validation on Ubuntu 24.04 x86_64 (not Fedora): 33 standard tests plus both opt-in native-keystore tests pass; Clippy (engine, CLI and desktop) and formatting pass; the frontend builds; the native desktop smoke passes 15/15 checks under Xvfb with a disposable keyring; DEB/RPM/AppImage build with verified checksums; the DEB installs, launches for a bounded check and uninstalls. Evidence: milestone-a-validation.txt.

From 2026-11-11, GitHub refused Actions jobs for account billing reasons. Hosted CI run 50397763467 at 4d67b0c passed on all four targets (2026-12-18): Ubuntu x64, Windows x64, macOS Intel and macOS Apple Silicon. Each target passed formatting, Clippy, native tests (33 passed and 2 opt-in keystore tests ignored; Windows ran 32 because the symlink test is Unix-only), the frontend build, `npm audit`, the release CLI `doctor` check, desktop packages and artifact collection. The Ubuntu prerequisite step using the canonical HTTPS mirror completed in 26 s. GitHub Actions billing is restored. Windows and macOS GUI interaction and installer installation remain unverified.

PR analysis: #6, #7 and #8 all target main. #8 contains every commit of #6 and every file change of #7. #7's only extra commit is its merge of scoped-http, whose content #8 already has. Merging #7 then #8 sequentially would produce a MILESTONES.md conflict.

Security follow-up (2026-12-19): added `.github/workflows/security-audit.yml` and `.cargo/audit.toml`. cargo-audit 0.23.0 scans Cargo.lock on push, pull request and weekly; vulnerabilities fail through its exit status, and unmaintained, unsound and yanked findings remain visible warnings. No advisory is ignored. Verified locally: the current lockfile exits 0 with 6 warnings, and the pre-remediation lockfile from 86a57f7 exits 1 with 6 vulnerabilities. Policy and the warning inventory are in docs/development/security-audit.md. This also corrects the earlier claim that chrono and zbus/zvariant were not compiled: they reach nodin through Tauri build tooling and the Linux keyring backend.

## Milestone B: editor completeness — 2026-12-19 (Claude Code)

Approved scope, on branch `feature/editor-completeness` from main `a43df1d`:

1. Editor split into `api.ts`, `graph.ts`, `runs.ts` and focused components with unchanged DOM order and texts (15/15 smoke checks before any feature work).
2. Visual IF/ELSE: `logic.if` exposes labelled true/false/always handles; connections persist the engine port; edge labels and colours; execution verified through the UI (true branch succeeds, false branch skipped).
3. Retry attempts/backoff per node and workflow timeout, within the engine's limits (1–10, 0–60 s, 0.01–86400 s); the engine still validates.
4. Typed forms for the built-in node types with the Advanced JSON fallback; invalid JSON is explained inline and changes nothing.
5. Execution inspector: tabbed right panel, run history, read-only node details through the new `run_get` IPC, canvas status colouring for the edited workflow only, Approve/Cancel/Review-and-resume for the selected run.
6. Unsaved-change indicator and in-app confirmation before New/Open; Save validates through the new `validate` IPC and shows the engine's message; transactional `Engine::delete_workflow` with CLI `workflow delete --yes`, desktop confirmation and a documented policy that keeps execution history (docs/workflow-engine/deletion-policy.md).
7. Tests: 6 engine deletion tests (including resume of a retained run after deletion), 1 CLI test, 11 frontend unit tests (`npm run test:ui`, added to CI), 22 native desktop smoke checks (7 new). Docs: docs/desktop/editor.md.

Known limits: closing the window does not prompt about unsaved edits; no undo/redo; the node registry refactor and keyring 4 migration remain separately gated. Evidence: evidence/milestone-b-validation.txt.

## Milestone B.1: stabilisation — 2026-12-19 (Claude Code)

Branch `feature/b1-stabilization` from main `1d8bd70`, under the owner's full implementation authorization and the approved ADR-005, ADR-006 (step 1), ADR-013 and ADR-020.

1. Schema 7 with a version gate, pre-migration `VACUUM INTO` backup and a transactional migration that re-checks the version (`crates/nodin-core/src/schema.rs`).
2. Capability-bound grants: several grants per workflow (folder aliases, HTTP origins, credentials), SHA-256 capability fingerprints, automatic narrowing, invalidation and revalidation on save, run-time fingerprint check (`grants.rs`). The audit probe defect (moving a node invalidated grants) is fixed.
3. Migration from schema 6 with identical scopes, never wider (property test), legacy tables renamed so older binaries fail closed.
4. Append-only `audit_events` (triggers reject UPDATE/DELETE) for grant, credential, plugin and deletion events.
5. CLI: `permissions grants|revoke|audit`, `--alias`, `--origin`; `doctor` integrity checks with exit status 3.
6. Desktop: dedicated Rust commands with native confirmations for granting and deleting; native folder picker; Rust close/quit guard for unsaved edits and active runs; focus trap; connected-node deletion confirmation; live refresh; grant state badges and revoke by id.
7. CI: desktop smoke and desktop clippy on all four targets.
8. Tests: 53 engine/CLI tests (11 grant tests), 2 opt-in keystore tests, 11 frontend unit tests, 29 desktop smoke checks.

Evidence: evidence/milestone-b1-validation.txt. Known limits: `engine_call` still exists for non-sensitive methods (removed in C); method grants are per exact method, not per method class; audit export is Milestone K.

## Milestone C: platform foundations — 2026-12-19 (Claude Code)

Branch `feature/c-registry` from main `0560abd`, under the owner's full implementation authorization. The work implements these approved register entries:

- ADR-001 (node registry);
- ADR-006 (scoped IPC, completed);
- ADR-015 (signed plugins, trust and revocation);
- ADR-017 (portable format);
- ADR-023 (supply chain);
- ADR-002 (spike record only).

1. **Node registry** (`registry.rs`):
   - descriptors and handlers for all 13 built-in types;
   - `kind@version` resolution, and run pinning through `nodeTypes`;
   - parameter schemas checked on save;
   - grant capability uses derived from descriptors, with byte-identical fingerprints (golden test);
   - `n3n nodes list|describe`.
2. **Signed plugins** (`trust.rs`, schema 8):
   - ed25519 packages over a domain-separated canonical content hash;
   - a trust store and a revocation list for plugin ids and keys;
   - checks at install, catalogue, run, approve and resume, before any state change;
   - publisher CLI (`keygen` writes the key file with mode 0600 and never overwrites one; `sign`);
   - SDK schemas for manifests and packages.
3. **Portable export envelope v1** (`portable.rs`): no secrets, grants, paths or history; imports report credential aliases as mapped or missing.
4. **Desktop:**
   - `engine_call` removed in favour of one Tauri command per operation;
   - native confirmation for plugin removal;
   - plugin trust labels;
   - forms generated from parameter schemas.
5. **Acceptance gaps closed within C:**
   - unsigned manifests need explicit development-mode consent (`--allow-unsigned`, or a native desktop confirmation) (DE-3);
   - runs pin the expression-language version (DE-2);
   - a golden test against the pre-registry engine (DE-1);
   - `n3n nodes docs` generates the committed node reference (DE-1).
6. **Supply chain:** `deny.toml`, `scripts/check_pins.py` and a `supply-chain` job; per-target CycloneDX SBOM artifacts.
7. **WASM spike:** wasmtime 51 adopted for Milestone I (fuel, epoch and memory limits; no ambient authority).
8. **Tests:**
   - 75 engine and CLI tests, of which 22 are new: registry 10, golden outputs 1, trust 6, portable 3, CLI 2;
   - 2 opt-in keystore tests;
   - 11 frontend unit tests;
   - 33 desktop smoke checks (4 new, including the LF-10 bridge-removal probe).

Security finding during the milestone: RUSTSEC-2026-0620 in curve25519-dalek 4.1.3, pulled in by ed25519-dalek 2. It was fixed by moving to ed25519-dalek 3 before any release.

Hosted CI from commit `12971ad` onward was refused by GitHub because of account billing. That is an owner action. The last hosted green run is `f6fee6a`.

Evidence: evidence/milestone-c-validation.txt, evidence/desktop-smoke-c.json, evidence/wasm-runtime-spike.txt.

Known limits:

- plugins are still data-only;
- there is no remote revocation feed;
- SDK licensing and publication wait on ADR-022 (owner decision).

## Milestone D: control flow, expressions and waits — 2026-12-19 (Claude Code)

Branch `feature/d-expressions`, from the final Milestone C commit `958ed3e`. It depends on PR #12, which waits for hosted CI, and is not merged before C. The work implements ADR-007 (expression language) and the D part of ADR-010 (durable waits).

1. **Expression language** (`expr.rs`, ADR-007):
   - a custom pure language, chosen against the register's criteria (docs/architecture/ADR-007.md);
   - language 1 is kept exactly; language 2 is opt-in per workflow;
   - bounded evaluation, strict mode and syntax checking on save;
   - `n3n expr eval`.
2. **Frame executor** (`executor.rs`):
   - top-level, loop-iteration and sub-workflow frames, with a checkpoint after each node;
   - routing nodes; an `error` output on every node;
   - error classification (`registry::Permanent`); node timeouts;
   - variables; a workflow error handler.
3. **Control-flow nodes** (`control.rs`): `logic.if@2`, `logic.switch@1`, `flow.merge@1`, `flow.loop@1`, `flow.subworkflow@1`, `data.setVariable@1` and `flow.wait@1`. They are appended to the registry, so existing types and outputs are unchanged.
4. **Durable waits:**
   - persisted `waiting_timer`/`waiting_event` state;
   - `resume_wait` by id, and `resume_wait_token` by a hashed single-use token;
   - CLI `runs resume-wait|resume-token`;
   - cancellation of waiting runs.
5. **Desktop:**
   - dynamic outputs, with handles re-measured when case outputs change;
   - control-flow forms, node timeout, workflow language, strict and error-workflow settings;
   - expression preview and wait resume, through the scoped IPC commands `expr_eval` and `run_resume_wait`.
6. **Tests:**
   - 111 engine and CLI tests, of which 36 are new:
     - expressions 13 (including 3 property tests of 10,000 cases each);
     - control flow 15 (a success and a failure path per family, loop recovery across an engine restart);
     - waits 5 (restart persistence, early refusal, single-use token, cancellation, waits inside loops and sub-workflows);
     - examples 1;
     - CLI 2;
   - 13 frontend unit tests;
   - 38 desktop smoke checks (5 new).

   The golden outputs recorded on main and the example outputs recorded at `958ed3e` still match.

Security review findings fixed before release:
- the run-state walker could rewrite a user value that contained `"status":"running"` (it now walks node records only);
- loop results were unbounded in the run record (now capped at 16 MiB);
- the expression deadline could be skipped by uneven step increments.

Known limits:
- waits do not resume by themselves until H1's timer service;
- every checkpoint rewrites the whole run record, so very large loops cost quadratic I/O (constant-cost checkpoints are LF-3, H1);
- strict expressions are opt-in;
- nodes in a workflow still run one at a time (parallelism is H1).

Evidence: evidence/milestone-d-validation.txt, evidence/desktop-smoke-d.json. Hosted CI is blocked by GitHub billing, so everything above is verified locally only.
