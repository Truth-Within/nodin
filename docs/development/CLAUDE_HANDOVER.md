# Codex → Claude technical handover

Audit date: 2026-12-18. Auditor: Claude Code (cloud session, Ubuntu 24.04 x86_64 container).
Scope: whole repository, every remote branch, open pull requests, hosted CI history, local build/test/desktop verification.
No application code was changed during this audit.

> **Status update (Milestone A, 2026-12-18):** §5.1 items 2 and 4 and parts of §5.2 have since been addressed: dependency advisories were fixed, evidence was filed, the CHANGELOG was updated, the stale spec was removed, and the PR analysis is complete. See the Milestone A entry in `MILESTONES.md`. This document otherwise remains the audit snapshot.

---

## 1. Executive summary

nodin (CLI `n3n`, by NodusWithin) is a local-first workflow automation product: a shared Rust engine (`nodin-core`) used by a Clap CLI and a Tauri 2 + React 19 + React Flow desktop editor, persisting to bundled SQLite.

- **`main` (500c887)** holds five merged milestones: Rust core/CLI/desktop, execution controls, declarative plugin SDK, cooperative cancellation and scoped filesystem.
- **Codex stopped with three stacked, open, un-merged PRs** that contain all later work:
  `#6 feature/scoped-http` ⊂ `#7 feature/native-credentials` ⊂ `#8 feature/execution-recovery`.
- **The latest Codex commit is `abc833d`** (2026-11-12 01:38 +0300, `feature/native-credentials`). The most advanced code is `86a57f7` on `feature/execution-recovery`, which contains everything in #6 and #7 plus reviewed recovery.
- **The stopping point:** Codex pushed a CI fix for stalled Ubuntu apt downloads (`24abcbd`) and merged it into the two later branches. **None of the four runs on those commits started**, because GitHub Actions refused them: *"recent account payments have failed or your spending limit needs to be increased."* The PRs are waiting for hosted validation that cannot run until the account's billing is fixed.
- **Independent verification in this audit:** the `feature/execution-recovery` code builds and passes **35/35 tests** (33 standard tests plus the 2 opt-in native-keystore tests), Clippy with `-D warnings`, rustfmt, Prettier and the TypeScript/Vite build. The Tauri desktop compiles, and **the native-window smoke suite passes 15/15 checks on Ubuntu 24.04** under Xvfb with a disposable gnome-keyring. Before this audit, that suite had only been run on Fedora.
- **A new blocker has appeared since Codex stopped:** `npm audit --audit-level=high` now fails on every branch. Vite 8.3.6 has a critical advisory (GHSA-p4f5-76q4-ffq7; npm proposes vite 8.4.4). CI would fail at that step even with billing restored.

---

## 2. Repository and Git state

| Item | Value |
|---|---|
| Remote | `origin https://github.com/Truth-Within/nodin` (private) |
| Default branch | `main` @ `500c887` (merge of PR #5, 2026-11-11) |
| Claude working branch | `claude/modest-ptolemy-d7o88o` @ `500c887` (identical to main before this report) |
| Uncommitted changes | None in the clone. No stashes. |
| History | Linear feature-branch → PR merges; no force-pushes observed |

### Remote branches

| Branch | Head | Status |
|---|---|---|
| `main` | 500c887 | Merged PRs #1–#5 |
| `feature/local-automation-core` | 37d7f4d | Merged (#1) |
| `feature/native-execution-controls` | 37351af | Merged (#2) |
| `feature/native-plugin-sdk` | d90cfb7 | Merged (#3) |
| `feature/native-cancellation` | 9a5c641 | Merged (#4) |
| `feature/scoped-filesystem` | 6e6fa4c | Merged (#5) |
| `feature/scoped-http` | 24abcbd | **Open PR #6**, last CI blocked by billing |
| `feature/native-credentials` | abc833d | **Open PR #7** (contains #6), last CI blocked by billing |
| `feature/execution-recovery` | 86a57f7 | **Open PR #8** (contains #6; credentials commit 525d825 + recovery d1338f8 + merge of 24abcbd) |

Containment was verified with `git merge-base --is-ancestor`. `feature/execution-recovery` is a superset of the other two open branches.

### Hosted CI history (workflow "Native validation and development packages")

| Commit | Result |
|---|---|
| 9e6b4a6 (HTTP) | ✅ all 4 targets |
| 7c6b74b (HTTP desktop test) | Windows/macOS ✅; Ubuntu ❌ 45-min timeout in `apt-get` (Azure mirror stall), before compilation |
| 525d825 (credentials) | Ubuntu cancelled (same apt stall); other jobs blocked by billing |
| d1338f8, 24abcbd, 86a57f7, abc833d | ❌ **jobs never started: billing / spending limit** |

So the `24abcbd` apt-mirror fix (`scripts/install_ci_linux.sh`) has **never run on a hosted runner**, and credentials/recovery have **no hosted validation on any platform**.

---

## 3. Technology stack and architecture

| Layer | Technology |
|---|---|
| Engine | Rust 2021, Tokio, `rusqlite 0.37` (bundled SQLite, WAL), `cap-std 4` (filesystem capabilities), `fs2` (file locks), `uuid` |
| HTTP (branch) | `reqwest 0.13` with Rustls; no proxy, no redirects, no retries |
| Credentials (branch) | `keyring 3.6.3` with native backends (Secret Service / Credential Manager / Keychain), `zeroize`, `rpassword` |
| CLI | `clap 4` derive, binary `n3n` |
| Desktop | Tauri 2 (`core:default` permissions only, strict CSP), one IPC command `engine_call(method, payload)` |
| Frontend | React 19.3, `@xyflow/react` 12, TypeScript 7, Vite 8.3.6, Prettier |
| CI | GitHub Actions matrix: ubuntu-24.04, windows-2022, macos-15-intel, macos-15 (arm64) |
| Decisions | ADR-001 (Python/Electron, superseded), **ADR-002 (Rust-first, accepted)** |

### Workspace layout

```
crates/nodin-core/   shared engine: lib.rs (graph, engine, executor, scheduler),
                     filesystem.rs, plugins.rs, [http.rs, credentials.rs, recovery.rs on branches]
crates/n3n/          CLI; tests/cli.rs exercises real child processes
apps/nodin/          Tauri shell (src-tauri) + React editor (src/main.tsx, src/smoke.ts)
sdk/plugin.schema.json, examples/*.json, docs/**, scripts/*.py
legacy/python-electron/   archived prototype (ADR-001); not built or tested
```

### Engine design

- **Workflow model:** `schemaVersion: 1`, `nodes[] {id, type, parameters, retry, position, ...extra}`, `connections[] {from, to, port: out|true|false}`, `variables` and `settings`. Unknown fields are preserved with `#[serde(flatten)]`.
- **Validation:** fixed allow-list of node types (`TYPES`), size limits, and topological ordering with cycle rejection. Only `logic.if` may use the `true` and `false` ports.
- **Execution** (`Engine::execute_run`): sequential walk in topological order. A run record (JSON) is checkpointed to `runs` after every node. Per-node retry uses exponential backoff. The workflow deadline comes from `settings.timeout` (default 3600 s). Cancellation polls the `cancellations` table every 50 ms through `tokio::select!`.
- **Expressions:** only whole-string `{{path.to.value}}` lookups against `{input, nodes, variables, item}`. No interpolation inside strings and no operators.
- **Approval:** the run pauses as `waiting_approval`. `approve` atomically claims it with an SQL `UPDATE ... WHERE status='waiting_approval'` and resumes from the immutable snapshot stored in the run.
- **Scheduler:** `n3n up [--detach]` runs a single-instance service (lock file `rust-engine.lock`). It polls interval schedules every 100 ms and stops gracefully through the `service_control` table.
- **Permission model:** every grant is bound to the **exact serialized, plugin-expanded workflow definition**. Any edit makes the grant stale. Grants are local only and never exported. On `main` and the branches there is one filesystem grant (one root folder), one HTTP grant (one origin plus methods) and N credential grants per workflow.
- **Migrations:** an inline `CREATE TABLE IF NOT EXISTS` batch with a `migrations` marker table (versions 1–4 on main, 5–6 on the branches).
- **Concurrency:** one `Arc<Mutex<rusqlite::Connection>>` per engine instance. Cross-process coordination uses SQLite (busy_timeout 5 s) plus OS file locks. On the recovery branch every run holds `run-locks/<uuid>.lock`.

### Node catalogue

| main | branches add |
|---|---|
| trigger.manual, data.identity, data.set, data.map, logic.if (equality only), flow.delay, flow.fail, flow.approval, file.read/create/list/mkdir, `plugin.<id>` (declarative alias of data.identity/set/map) | http.request (with optional literal `credential` bearer reference) |

### Desktop editor (current capabilities)

The editor (`apps/nodin/src/main.tsx`, 725 lines on the recovery branch) is a single React component with:
- a workflow picker, New/Save/Run and a light/dark theme toggle
- a node library list (click or drag), a React Flow canvas with background, controls and minimap
- a node inspector with a **raw JSON parameter textarea**
- panels for plugin install/remove, folder grants and, on the branches, HTTP grants, credentials and the recovery review
- execution history rendered as **raw JSON** of the 5 latest runs, plus Cancel/Approve/Resume buttons

A debug-only smoke harness (`smoke.ts`, enabled by `NODIN_SMOKE_REPORT`) drives the real window end to end.

---

## 4. Verification performed in this audit

Environment: Ubuntu 24.04.5, Rust 1.97.0, Node 22.23.5 (CI uses Node 24), WebKitGTK 4.1 2.52.6 (installed for this audit).

| Check | main @ 500c887 | execution-recovery @ 86a57f7 |
|---|---|---|
| `cargo fmt --check` | ✅ | ✅ |
| `cargo test -p nodin-core -p n3n --locked` | ✅ 25 passed | ✅ 33 passed, 2 ignored |
| Opt-in keystore tests (`-- --ignored`, disposable gnome-keyring) | n/a | ✅ 2 passed (`native_store_authenticated_http_and_redaction`, `native_cli_secret_input_is_not_echoed`) |
| `cargo clippy ... -D warnings` | – | ✅ |
| `npm ci`, `npm run format:check`, `npm run ui:build` | – | ✅ |
| `npm audit --audit-level=high` | ❌ | ❌ **vite 8.3.6 critical (GHSA-p4f5-76q4-ffq7)** |
| `cargo build -p nodin-desktop --features tauri/custom-protocol` | – | ✅ |
| `scripts/smoke_desktop.py` (Xvfb + D-Bus + gnome-keyring) | – | ✅ **15/15 checks** |

Notes:
- The vite advisory affects the **dev server** (`npm run ui:dev`/`tauri dev`). It does not affect the built desktop bundle, but CI treats it as a hard failure.
- Not run here: `tauri build` packaging (DEB/RPM/AppImage), Windows and macOS. Those need hosted CI.

---

## 5. Unfinished and partially implemented work

### 5.1 Blocking (stops merging the open work)

1. **GitHub Actions billing.** Hosted runs are refused at the account level. Only the repository owner can fix this (GitHub → Settings → Billing & plans). Until then, no PR can show green checks.
2. **Vite critical advisory.** `npm audit` fails. The fix is a pinned dev-dependency bump (vite → ≥ 8.4.4, checking `@vitejs/plugin-react` compatibility).
3. **Untested CI repair.** `scripts/install_ci_linux.sh` (Azure → canonical HTTPS mirror) has never executed on a hosted runner.
4. **Stacked PRs #6/#7/#8 are unmerged.** #8 contains all three. They need a merge strategy decision (see §7).

### 5.2 Housekeeping debt observed

- The newest evidence files (`rust-http-tests.txt`, `tauri-*-runtime.json`, `native-keystore-tests.txt`, etc.) sit in `docs/development/` instead of `docs/development/evidence/`, which earlier milestones used.
- `CHANGELOG.md` still describes the Python/Electron 0.1.0 prototype and does not mention any Rust milestone.
- `n3n.spec` (a PyInstaller spec referencing a non-existent root `n3n.py`) is a stale prototype artefact at the repository root.
- `THIRD-PARTY-NOTICES.txt` is regenerated wholesale on each dependency change (≈50k-line diffs), which makes PRs hard to review.
- The GitHub Actions in use (`checkout@v4`, `setup-node@v4`) trigger Node 20 deprecation warnings.

### 5.3 Product gaps (from `RUST-STATUS.md` and code review)

**Editor (largest user-facing gap)**
- **Conditional branches cannot be authored in the UI.** New edges are created with no `port`, so they always save as `out`. `logic.if` true/false wiring is only possible through imported JSON. Codex's status matrix acknowledges this.
- Retry policy and workflow timeout have no controls (they are preserved, but cannot be edited).
- Parameters are edited as raw JSON. There are no per-node-type forms and no validation feedback before Save.
- Execution history is a raw JSON dump. There is no per-node status overlay on the canvas and no run inspector.
- There is no unsaved-changes indicator, undo/redo, copy/paste, workflow delete or rename-by-id.
- `main.tsx` is one monolithic component, which needs decomposition before much more UI is added.

**Engine**
- Expressions are whole-value lookups only: no string templating and no comparison operators. `logic.if` supports equality only.
- Triggers: manual and fixed interval only. There are no cron/calendar triggers, webhooks or file watchers.
- One filesystem root and one HTTP origin per workflow.
- No subworkflows, loops over items with per-item node execution, merge-node semantics, or parallel branches.
- Node dispatch is a hard-coded `match` on strings in `lib.rs`. There is no node trait or registry, so each new integration touches validation, dispatch and the UI library separately.
- Migrations are an append-only inline SQL batch with no down-migrations or version gating.

**Integrations not started:** process/command execution, executable plugin adapters, AI, browser, media, OS automation, PostgreSQL, distributed workers, OAuth, encrypted portable credential fallback.

**Release:** no code signing or notarization (credentials not supplied). Windows and macOS GUI and installer interaction has never been verified.

---

## 6. Exact development stopping point

1. Codex finished **reviewed execution recovery** (`d1338f8`), recording 33 tests and 15 Fedora desktop checks.
2. Codex diagnosed Ubuntu CI timeouts as an apt mirror stall and committed `24abcbd` on `feature/scoped-http`.
3. Codex merged that fix into `feature/execution-recovery` (`86a57f7`) and `feature/native-credentials` (`abc833d`) and pushed all three.
4. All resulting runs were rejected by GitHub billing before any job started. MILESTONES.md says "Hosted validation remains pending." No later commits exist.

**Resume point: get PRs #6–#8 hosted-green and merged, then continue with product work.**

---

## 7. Proposed next milestone

### Milestone A — "Unblock and land" (no architectural change)

Goal: bring all finished Codex work onto `main` with verified CI.

1. **Owner action:** restore GitHub Actions billing or spending limit.
2. Build on `feature/execution-recovery` (the superset). Bump vite to a patched release so `npm audit` passes, then re-verify the build and desktop smoke.
3. Move the misplaced evidence files into `docs/development/evidence/`. Update `CHANGELOG.md` for the Rust milestones and remove the stale `n3n.spec`. Keep all history.
4. Push, then watch the four-platform CI, including the first real run of the apt-mirror fix. Fix genuine failures; never skip tests.
5. **Merge strategy (owner decision):**
   - **(a) Recommended:** merge #6 → #7 → #8 in order, which preserves review granularity.
   - **(b)** Merge #8 alone and close #6/#7 as included.

   I cannot approve or merge PRs myself. Merging is yours.

### Milestone B — "Editor completeness" (after A; small, contained frontend work)

1. Port-aware connections: dedicated `true`/`false` source handles on `logic.if` nodes, with the port written to the edge.
2. Retry/timeout controls and per-node-type parameter forms, with the JSON textarea kept as an advanced fallback.
3. A run inspector: per-node status and output, plus status colouring on the canvas for the selected run.
4. An unsaved-changes indicator, workflow delete, and validation feedback before Save.
5. Split `main.tsx` into components. Extend `smoke.ts` to cover every new control.

### Candidate later milestones (each needs approval)

- **Node registry refactor (architectural):** replace string dispatch with a `NodeKind` trait and registry in `nodin-core`. Validation, execution, catalogue metadata and parameter schemas would come from one place, and the editor would render forms from those schemas. This is the main structural change I would recommend before adding many more integrations. **I will not start it without your approval.**
- Expression upgrade (string interpolation, comparisons) and richer `logic.if`.
- Cron triggers and a local webhook trigger, with explicit loopback-only grants.
- Process execution adapter under the same grant model.
- Multiple grants per workflow (several folders or origins).

---

## 8. Commands to reproduce this audit

```sh
git fetch origin '+refs/heads/*:refs/remotes/origin/*'
git worktree add ../recovery origin/feature/execution-recovery && cd ../recovery
cargo fmt --all -- --check
cargo clippy -p nodin-core -p n3n --locked -- -D warnings
cargo test -p nodin-core -p n3n --locked
npm ci && npm run format:check && npm run ui:build && npm audit --audit-level=high
# Desktop (Linux): apt install libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev xvfb gnome-keyring dbus-x11
cargo build -p n3n && cargo build -p nodin-desktop --features tauri/custom-protocol
xvfb-run -a dbus-run-session -- sh -c 'printf x | gnome-keyring-daemon --unlock --components=secrets >/dev/null; \
  python3 scripts/smoke_desktop.py --report /tmp/nodin-smoke.json'
# Opt-in native keystore tests (inside the same dbus/keyring session):
cargo test -p nodin-core -p n3n --locked -- --ignored
```
