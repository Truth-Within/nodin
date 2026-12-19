# Security and reliability roadmap

**Status:** Planning proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed, and no security change has been made. Remediations name decisions in [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md), approved by the owner on 2026-12-19.

**Scope:** `main` at `a43df1d` and PR #9 at `4e95970`. Evidence paths follow the shorthand in [FULL_CAPACITY_GAP_ANALYSIS.md](FULL_CAPACITY_GAP_ANALYSIS.md#2-master-capability-matrix).

**Classification**
- **Confirmed vulnerability:** an exploitable flaw with a demonstrated path.
- **Design weakness:** confirmed behaviour that weakens security or reliability, with no known exploit today.
- **Theoretical risk:** depends on an attacker capability that has not been demonstrated.
- **Maintenance warning:** a dependency advisory that is not a vulnerability.

**No confirmed exploitable vulnerability was found.** `npm audit` and `cargo audit` report 0 vulnerabilities. The items below are design weaknesses, theoretical risks and maintenance warnings.

## 1. Current security controls (verified)

| Control | Evidence |
|---|---|
| Content-Security-Policy `default-src 'self'`; only IPC is allowed in `connect-src`; no remote content | `apps/nodin/src-tauri/tauri.conf.json` |
| Tauri capability `core:default` only; no fs, shell or http plugins | `src-tauri/capabilities/default.json` |
| Filesystem access through cap-std directory handles. Relative paths only. Symlink-escape, traversal and size tests. `file.create` never overwrites. | `core/filesystem.rs`; `ct/filesystem.rs` |
| HTTP restricted by origin and method grant. No redirects, no proxy, no automatic retries. 1 MiB caps. Credentials only over HTTPS, except numeric loopback. Errors omit URLs. | `core/http.rs`; `ct/http.rs` |
| Secrets only in the OS keyring, held in `Zeroizing<String>`; the credential is redacted from stored responses (raw and JSON-escaped forms) | `core/credentials.rs`; `ct/credentials.rs` |
| Grants use **exact-definition binding**: each is bound to the exact plugin-expanded definition, and a stale grant is refused | `http.rs`, `filesystem.rs`, `credentials.rs`; `ct/http.rs::stale_wrong_origin…` |
| Plugins are data only and may not request permissions | `core/plugins.rs`; `ct/plugins.rs::rejects_privileged…` |
| Smoke instrumentation only in debug builds with an environment variable set | `src-tauri/src/lib.rs::smoke_enabled` |
| Dependency auditing in CI: weekly, on push and on pull requests; vulnerabilities fail the build | `.github/workflows/security-audit.yml`, `.cargo/audit.toml` |

## 2. Risk register

### Critical
None identified.

### High

| ID | Issue | Type | Evidence | Consequence | Remediation | Target |
|---|---|---|---|---|---|---|
| H-1 | **The desktop IPC breaks least privilege.** One `engine_call` exposes 27 methods (grants, credential set and delete, plugin install, delete, run) to any script running in the webview. | Design weakness | `src-tauri/src/lib.rs::engine_call` | If script injection ever happens (through a compromised npm dependency in the bundle, a future feature that renders untrusted HTML, or a CSP regression), the script could grant itself folder or HTTP access, exfiltrate data via granted origins, or delete workflows. Today the CSP and the absence of remote content make injection unlikely, so this is not a current vulnerability. | Separate commands per capability, with Tauri capability scoping. Native, Rust-owned confirmation for grant, credential, plugin and delete actions. A CSP regression test. See [TARGET_ARCHITECTURE.md §7](TARGET_ARCHITECTURE.md#7-permission-grant-and-ipc-model). | B.1 (native confirmations, ADR-006); C (scoped commands) |
| H-2 | **Grant binding is too coarse.** Any change to the definition, including moving a node, invalidates every grant (confirmed by runtime probe). The tables also allow only one folder and one origin per workflow. | Design weakness (usability and security) | `file_grants` and `http_grants` keyed by workflow `id`; serialized-definition comparison | Users are trained to re-grant routinely ("grant fatigue"), which weakens the value of reviewing grants. Workflows that need two folders or origins cannot be expressed safely, which pushes users toward broad grants such as a home-directory root. | Capability-bound grants ([TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants), ADR-005) with several grants per workflow and a migration that never widens access | B.1 (fingerprints from built-in node knowledge); C (fingerprints from registry declarations) |
| H-3 | **Runs are owned by the process that started them.** Closing the desktop window or killing the CLI leaves runs in `running` until someone recovers them by hand. | Reliability weakness | `Engine::run` runs in the caller; `recovery.rs` | Silently stalled automations; possible repeated side effects on resume (mitigated by the review requirement) | Executor ownership protocol ([TARGET_ARCHITECTURE.md §3.2](TARGET_ARCHITECTURE.md#32-executor-ownership-protocol), ADR-004): service executor, atomic claims, leases and heartbeats, in-process fallback; a close guard that warns about active runs | H1; close guard in B.1 |

### Medium

| ID | Issue | Type | Evidence | Remediation |
|---|---|---|---|---|
| M-1 | Every checkpoint rewrites the whole run record (snapshot plus all outputs, up to 4 MiB per node) | Reliability and performance | `Engine::checkpoint` | Normalized storage and output blobs (H1, ADR-003, ADR-014) |
| M-2 | Synchronous SQLite calls under a std `Mutex` on Tokio worker threads; cancellation is polled every 50 ms per run | Reliability and performance | `Engine { db: Arc<Mutex<Connection>> }`; `wait_for_cancellation` | Single database owner thread (ADR-013); cancellation through a notification channel (H1) |
| M-3 | Retries apply to every error, including permission and validation errors | Reliability | `execute_run` | Classify errors as retryable or not; never retry permission denials (D) |
| M-4 | Missing expression paths silently become `null` | Correctness | `resolve` | Strict mode in the new expression language (D) |
| M-5 | No audit log for grant, credential and plugin changes | Accountability | none | Append-only `audit_events` table plus a CLI and UI viewer (B.1 events; K export) |
| M-6 | Run inputs and outputs are stored in plaintext SQLite and kept forever. Only bearer credentials are redacted; secrets that a workflow places in its own data are stored as-is. | Data exposure | `runs.body` | Retention policy (H1); user-defined redaction rules (H1); optional encryption at rest (J2) |
| M-7 | No unsaved-change guard when the window closes; Backspace deletes without confirmation or undo | Data loss (user content) | PR #9 limitations | B.1 |
| M-8 | Desktop UI and OS keystore behaviour are not exercised on Windows or macOS | Verification gap | CI has no desktop smoke step | B.1: run the in-app smoke suite in CI on all four targets (ADR-020); temporary keychain on macOS |
| M-9 | The scheduler runs scheduled jobs sequentially; a long run delays every other schedule | Reliability | `serve` | Job queue with concurrency limits (H1) |
| M-10 | **DNS rebinding between grant check and connect.** The origin grant compares host names; reqwest resolves at request time, and there is no check on the resolved address range. A hostile DNS server for a granted host could point it at loopback or a private address. | Theoretical risk | `core/http.rs` | Resolve, check every address, connect to the checked address; deny non-public ranges unless named ([TARGET_ARCHITECTURE.md §7.3](TARGET_ARCHITECTURE.md#73-network-egress-and-dns-controls), ADR-016). F |
| M-11 | **No schema-version gate.** An older binary opening a database migrated by a newer one is not refused. | Data-integrity weakness | `core/lib.rs` (`Engine::open`) records versions 1–6 in a `migrations` table with `CREATE … IF NOT EXISTS` / `INSERT OR IGNORE`; nothing refuses a database that holds a higher version | Refuse to open a newer `user_version`; back up before every migration (ADR-013). B.1 |
| M-12 | **AI data leakage (future).** Once AI nodes exist, workflow data could reach an external provider. A credential redaction alone does not protect data. | Design risk (future) | No AI code exists | Data classification, provider trust levels, explicit `ai.send` grants, local-only mode, redaction, trace retention ([AI_AGENT_ARCHITECTURE.md §3](AI_AGENT_ARCHITECTURE.md#3-data-protection-and-security-model), ADR-012). G |
| M-13 | **SQLite on network filesystems.** WAL mode is unsafe when `NODIN_HOME` is on NFS or SMB; corruption is possible. | Theoretical risk | `core/lib.rs` sets `PRAGMA journal_mode=WAL` unconditionally; no filesystem check | Detect network filesystems at open and refuse, or warn and use rollback-journal mode with a single process (ADR-013). H1 |

### Low

| ID | Issue | Type | Remediation |
|---|---|---|---|
| L-1 | `n3n doctor` checks nothing: database integrity, keyring reachability and service status are not tested | Supportability | Real health checks |
| L-2 | No backup or restore command in the Rust CLI (the prototype had one) | Recoverability | `n3n backup` using SQLite's online backup API |
| L-3 | The webhook-free design currently means no listening sockets. Keep that property explicit as triggers arrive. | Defensive note | Loopback by default; authentication tokens; tests |
| L-4 | Grant-refusal and keystore errors are generic. That is good for leakage, but they can be hard to diagnose. | UX | Error codes plus documentation links |
| L-5 | **Backups cannot include keyring secrets.** A restore onto a new machine needs every credential re-entered. | Recoverability (by design) | Restore lists credentials needing re-entry; grants restored only when their credential exists (H1). Documented, not "fixed": exporting secrets would weaken security |

### Process risks

| ID | Issue | Evidence | Mitigation |
|---|---|---|---|
| P-1 | **Unverifiable commit references in reports.** A report named commit `e434f14e94913e0911f0d978a70d2e7c9d983eaea` as the PR #8 merge. It is 41 hex characters (a SHA-1 has 40), exists in no local or remote ref, and GitHub returns 422 "No commit found". The verified merge commit is `a43df1d54479a9971fd9f8a7002c7c94983eaea4`. | [FULL_CAPACITY_GAP_ANALYSIS.md §0](FULL_CAPACITY_GAP_ANALYSIS.md#0-verified-repository-state) | Quote commit ids from `git rev-parse` or the GitHub API output only; reports give the full 40-character id plus the short form; reviewers verify with `git cat-file -t` |

### Maintenance warnings (cargo-audit, informational)

| Crate | Advisory | Path into nodin | Exploitability | Action |
|---|---|---|---|---|
| glib 0.18 | RUSTSEC-2024-0429 (unsound `VariantStrIter`) | Tauri GTK3 stack (wry, webkit2gtk) on Linux | nodin does not call the affected iterator. Theoretical. | Track Tauri's move to GTK4 or webkit2gtk-6; no local fix |
| proc-macro-error | Unmaintained | Build-time, through the GTK bindings | Build-time only | Upstream |
| chrono | Unmaintained warning | serde_with → tauri-utils (build tooling) | Not in the engine runtime | Upstream |
| zbus_names, zvariant, zvariant_derive | Unmaintained (zbus 4 line) | keyring 3.6.3 → secret-service 4 → zbus 4 (**Linux runtime**) | Credential IPC with the Secret Service | Keyring 4 migration (below) |

**Keyring 4 implications** (docs.rs, 2026):
- `keyring` 4.x is now a sample crate. The API moved to `keyring-core` 1.x, with separate per-platform store crates:
  - `zbus-secret-service-keyring-store` or `dbus-secret-service-keyring-store` on Linux;
  - `apple-native-keyring-store` on macOS;
  - `windows-native-keyring-store` on Windows.
- Release 4.1.3 was yanked, and some API calls were renamed (for example `new_with_target` became `new_with_modifiers`).

The migration therefore means:
1. Choose a store crate per platform and register it at start-up.
2. Verify that existing entries (service `nodin.<profile>`, user `<uuid>`) are still readable. Write a migration test that creates an entry with 3.6.3 and reads it after the upgrade.
3. Re-run the opt-in keystore tests on all three operating systems, which requires the CI keystore setup from B.1.

Recommendation: a separate, approved task after B.1, because it has runtime security impact.

## 3. Reliability assessment

| Property | Status | Notes |
|---|---|---|
| Crash consistency | Good for completed nodes | Saved before and after each attempt; reviewed resume |
| Exactly-once side effects for external systems | Not provided and **not planned** | The target is at-least-once delivery plus deduplication by key (effectively-once processing), idempotency keys where APIs support them, and reviewed recovery for everything else |
| Concurrent client safety | Good for approval, cancellation and deletion | Atomic claims, IMMEDIATE transactions, file locks |
| Restart recovery | Manual | Automatic recovery only for nodes marked idempotent (H1) |
| Resource exhaustion | Partly bounded | Per-node caps exist; per-run budgets in H1, sandbox budgets in I, AI budgets in G |
| Long-running waits | Held in memory (`flow.delay`) | Split by ADR-010: D defines wait semantics and persisted waiting state; H1 provides the durable wakeup and scheduling infrastructure; E provides trigger sources and event delivery into waits |

### 3.1 Database reliability (ADR-013, ADR-014)

The rules are specified in [TARGET_ARCHITECTURE.md §3.4](TARGET_ARCHITECTURE.md#34-database-reliability). In summary:

| Concern | Rule | Milestone |
|---|---|---|
| Writers and readers | One owner thread per process holds the write connection; readers use separate read-only connections; cross-process writes serialize through IMMEDIATE transactions with a busy timeout | H1 |
| WAL growth | Periodic `wal_checkpoint(TRUNCATE)` when the WAL passes a size threshold, and at clean shutdown | H1 |
| Migration safety | Online backup before each migration; one transaction per migration; an interrupted migration restores from the backup; large rewrites use copy-then-swap | B.1 (gate), H1 (backups, copy-then-swap) |
| Version gate | Refuse to open a database whose schema is newer than the binary (M-11) | B.1 |
| Backup and restore | `n3n backup` / `n3n restore` with integrity and version checks; keyring secrets excluded (L-5) | H1 |
| Blob integrity | Write-then-fsync-then-rename; SHA-256 verified on read | H1 |
| Retention | Per-workflow policy, background sweep, blob garbage collection | H1 |
| Network filesystems | Detection at open (M-13) | H1 |

### 3.2 Supply chain (ADR-023)

| Control | Today | Planned |
|---|---|---|
| Vulnerability audit | `npm audit`, `cargo audit` in CI; 0 vulnerabilities | Unchanged; informational warnings get dated rationales (LF-11) |
| Licence and source policy | none | `cargo-deny` (C) |
| SBOM | none | Generated in CI (C), published per release (S) |
| Release provenance | Checksums and provenance files | Signed attestations (S) |
| Plugin supply chain | Data-only plugins, unsigned | Signed packages, trust store, local revocation list (C); remote revocation feed (O) (ADR-015) |
| Lockfiles | Committed | `--locked` builds in CI (C) |

### 3.3 Network egress (ADR-016)

Today, the only network control is the origin-and-method grant. F adds resolve-then-check-then-connect egress controls, private-range denial, a redirect policy inside the grant set and engine-enforced rate limits. J2 adds organisation egress allow-lists. Tests are listed under INT-2 in [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md#23-ai-and-integration-maturity).

## 4. Future security capabilities, by milestone

| Capability | Milestone |
|---|---|
| Native confirmations, audit events, capability-bound grants, schema-version gate | B.1 |
| Scoped IPC, signed plugins, trust store, local revocation, `cargo-deny`, SBOM | C |
| WASM sandbox, process runner with per-OS isolation | I |
| Egress and DNS controls, rate limits | F |
| OAuth 2.0 with PKCE, token refresh, credential types, rotation reminders | J1 (before F) |
| AI data classification, provider trust levels, `ai.send` grants, redaction, MCP isolation, agent tool policies | G |
| External secret managers (1Password CLI, HashiCorp Vault, cloud key management), encryption at rest | J2 |
| Users, workspaces, RBAC, SSO (OIDC), MFA through the identity provider, organisation policies (node types, egress, AI providers) | J2 (Tier 2 only; the desktop stays single-user) |
| Release signing, notarization, signed updater manifests, attestations | S (independent track; needs owner credentials) |

## 5. Urgency summary

1. **Now (B.1, after owner approval of ADR-005, ADR-006, ADR-013 and ADR-020):** capability-bound grants (H-2); schema-version gate (M-11); close guard and active-run warning (H-3, M-7); desktop smoke in CI on all four targets (M-8); native confirmation for grant and delete actions (H-1, partly).
2. **Next (C, D, H1):** full scoped IPC (H-1); supply-chain controls; retry classification (M-3, D); executor ownership (H-3), normalized storage (M-1, M-2) and database reliability (M-13, L-2) in H1.
3. **With capabilities (F, G):** egress and DNS controls (M-10); AI data protection (M-12).
4. **Later:** keyring 4 (ADR-008, separate approval); encryption at rest (M-6, J2); organisational features (Tier 2).
