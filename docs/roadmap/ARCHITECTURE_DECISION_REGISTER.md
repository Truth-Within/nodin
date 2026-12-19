# Architecture decision register

**Status:** Revision 3, 2026-12-19. On 2026-12-19 the owner approved the recommended direction of this register as the implementation baseline, including the six decisions blocking B.1 (ADR-005, ADR-006, ADR-011, ADR-013, ADR-020 and ADR-021), in the "Full Implementation Authorization" directive.

- **Approved** decisions are implemented as recommended. Where a recommendation is itself a process (ADR-007 and ADR-019: spike, then choose), the process is approved, and the eventual choice is recorded here with its reasoning when it is made.
- **ADR-022 stays Open.** It is a business and licensing decision that cannot be inferred from the architecture. The internal SDK foundations are built, but nothing is published or licensed until the owner decides.
- Implementation status (Not started, In progress, Implemented) is tracked per decision in the table below and in [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md).

**Permanent constraints (owner directive, 2026-12-19).** These override any recommendation in this register. Where a recommendation conflicts with them, the safer option is chosen and the conflict is recorded in the decision's entry.
1. Preserve the local-first architecture.
2. Desktop and CLI execution stay usable without a remote server.
3. Distributed execution stays optional.
4. Never silently widen existing workflow permissions.
5. Preserve existing workflows and execution history during migrations.
6. Keep third-party executable plugins isolated.
7. No unrestricted code execution in the core engine or the webview.
8. Never expose credentials to AI models.
9. The desktop application never depends on a cloud service.
10. Preserve the shared Rust execution core.

**Related documents**
- Design detail: [TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md)
- Milestones: [MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md)
- Risks: [SECURITY_AND_RELIABILITY_ROADMAP.md](SECURITY_AND_RELIABILITY_ROADMAP.md)

## Summary

| ID | Subject | Recommendation | Decide by (milestone) | Owner approval | Status |
|---|---|---|---|---|---|
| ADR-001 | Node registry and handler interface | `NodeDescriptor` plus `NodeHandler` trait; built-in nodes ported without behaviour change | Before C | Approved 2026-12-19 | Implemented in C (`registry.rs`): 13 built-in types, `type@version` pins, golden-output proof of unchanged behaviour |
| ADR-002 | Third-party code runtime | WebAssembly components first; separately granted process runner; no in-process scripting | Before C (direction), I (build) | Approved 2026-12-19 | Direction confirmed by a measured wasmtime 51 spike in C ([wasm-runtime-spike.md](../architecture/wasm-runtime-spike.md)); build in I |
| ADR-003 | Run storage model | Normalized `runs`, `node_runs` and snapshots, plus content-addressed blobs; JSON views stay compatible | Before H1 | Approved 2026-12-19 | Approved; not started |
| ADR-004 | Executor ownership | Local per-user service owns execution, with an in-process fallback that claims through the same leases | Before H1 | Approved 2026-12-19 | Approved; not started |
| ADR-005 | Grant model | Capability-bound grants: multiple grants per workflow, canonical capability fingerprints, migration that keeps or narrows scope | Before B.1 | Approved 2026-12-19 | Implemented in B.1 (schema 7); registry-declared capabilities in C |
| ADR-006 | Desktop IPC surface | Scoped commands per capability plus native confirmations owned by Rust | B.1 (confirmations), C (scoping) | Approved 2026-12-19 | Implemented: native confirmations in B.1; `engine_call` removed and one command per operation in C (smoke-tested bridge removal) |
| ADR-007 | Expression language | Spike against written criteria in D, then choose | During D | Approved 2026-12-19 | Decided and implemented in D: custom pure language, language 1 kept exactly (docs/architecture/ADR-007.md); strict-by-default for new workflows deferred to the next minor release |
| ADR-008 | Keyring 4 migration | Separate task in or after J1, with a test that reads back existing entries | J1 or later | Approved 2026-12-19 | Approved; not started |
| ADR-009 | Tracing foundation placement | Minimal tracing in H1; advanced observability in K | Before H1 | Approved 2026-12-19 | Approved; not started |
| ADR-010 | Who owns durable waits | D owns semantics and state, H1 owns durable timing infrastructure, E owns event sources | Before D | Approved 2026-12-19 | D part implemented: `flow.wait`, persisted waiting states, `resume_wait` and hashed single-use tokens; timer service (H1) and event sources (E) not started |
| ADR-011 | Product maturity tiers | Three tiers (local-first, headless server, distributed). Distributed is optional and not needed for local-first maturity | Now (roadmap approval) | Approved 2026-12-19 | Approved; not started |
| ADR-012 | AI data-sharing policy | Data classification plus provider trust levels plus an explicit `ai.send` authorization | Before G | Approved 2026-12-19 | Approved; not started |
| ADR-013 | Database ownership and migrations | Service is the only writer when running; transactional, version-gated migrations with automatic pre-migration backup | Before H1 | Approved 2026-12-19 | Version gate, pre-migration backup and transactional migration implemented in B.1; single writer in H1 |
| ADR-014 | Blob store | SHA-256 content-addressed files with write-then-rename, verified on read, garbage-collected by reference | Before H1 | Approved 2026-12-19 | Approved; not started |
| ADR-015 | Plugin signing and trust store | ed25519 publisher keys, local trust store, local revocation list | Before C | Approved 2026-12-19 | Implemented in C (`trust.rs`, schema 8); unsigned manifests need explicit development-mode consent |
| ADR-016 | Network egress and DNS controls | Resolve, check, then connect; block non-public addresses unless a grant names them explicitly | Before F | Approved 2026-12-19 | Approved; not started |
| ADR-017 | Portable workflow format and credential references | Versioned export; credentials referenced by alias and type and never exported; grants never exported | C (format), M (import mapping) | Approved 2026-12-19 | Format v1 implemented in C (`portable.rs`); import mapping UI in M |
| ADR-018 | Server-mode API and authentication | Optional headless server with token or OIDC authentication; desktop stays single-user | Before N1 | Approved 2026-12-19 | Approved; not started |
| ADR-019 | Local vector store | Choose after a licence and security review in G | During G | Approved 2026-12-19 | Approved; not started |
| ADR-020 | Cross-platform desktop UI testing | Run the existing in-app smoke suite in CI first; WebDriver optional later | B.1 | Approved 2026-12-19 | Implemented in B.1: smoke suite in CI on four targets |
| ADR-021 | Milestone sequence adjustment | Move the headless server part of N (N1) ahead of J2; run release signing as an independent track | Now (roadmap approval) | Approved 2026-12-19 | Adopted: the roadmap follows the adjusted sequence |
| ADR-022 | Plugin SDK licensing and distribution | Owner decision; the repository is currently proprietary | Before C publishes the SDK | Required (business) | Open; no SDK published or licensed (checked at end of C) |
| ADR-023 | Supply-chain controls | `cargo-deny` (sources and licences) and SBOM in C; release attestations in the signing track | C, signing track | Approved 2026-12-19 | C part implemented (`deny.toml`, `scripts/check_pins.py`, CycloneDX SBOM artifacts); attestations in the signing track |

## Decision details

### ADR-001: Node registry and handler interface
- **Options**
  - (a) Keep the hard-coded dispatch.
  - (b) A registry of descriptors plus a handler trait.
  - (c) Descriptors only, with dispatch generated by macros.
- **Recommendation:** (b).
- **Reasoning:** Each new node currently means editing the `TYPES` list, the `execute` function and branches in `execute_run`. A registry gives one place for schemas, capability declarations, forms and documentation.
- **Dependencies:** ADR-005 (capabilities feed grants) and ADR-015 (signed packages).
- **Security:** Capability declarations become enforceable inputs to the grant model. Descriptors must not be able to raise their own privileges.
- **Migration:** Existing workflows name types without a version, so they resolve to the built-in version `1`, which behaves exactly as today. Run snapshots record `type@version`.

### ADR-002: Third-party code runtime
- **Options**
  - (a) None.
  - (b) An embedded JavaScript engine in the core process.
  - (c) WebAssembly components (wasmtime) with no ambient authority.
  - (d) OS processes.
  - (e) Both (c) and (d).
- **Recommendation:** (e). WASM is the default for plugins and code nodes. The process runner exists only behind its own grant and never runs inside the core process. Reject (b).
- **Reasoning:** WASM gives deterministic CPU and memory limits and access only to capabilities the engine passes in. Processes are needed for Python or shell and for CLI tools, but they are harder to isolate.
- **Dependencies:** ADR-001, ADR-005.
- **Security:** The main threat is sandbox escape. Plan to fuzz host functions and test hostile modules (see the acceptance criteria). How well processes can be isolated differs by operating system and must be documented for each.
- **Migration:** None; this capability is new.

### ADR-003: Run storage model
- **Options**
  - (a) Keep one JSON body per run.
  - (b) Normalized tables plus blobs.
  - (c) An append-only event log with derived state.
- **Recommendation:** (b), with an append-only `run_events` table used for tracing (ADR-009).
- **Reasoning:** Today every checkpoint rewrites the snapshot and all outputs, so cost grows with the square of the node count. (c) is powerful but heavier than needed.
- **Dependencies:** ADR-013, ADR-014.
- **Security:** Blobs inherit run retention and must be deleted with their run.
- **Migration:** Copy the old JSON runs into the new tables, then switch over, with resumable progress markers. Keep `runs()` and `run_record()` responses identical, proved by tests over every existing fixture.

### ADR-004: Executor ownership
- **Options**
  - (a) Keep today's model, where the process that starts a run executes it.
  - (b) Execution only in the service.
  - (c) The service when available, otherwise an in-process fallback using the same claim protocol.
- **Recommendation:** (c). Specification: [TARGET_ARCHITECTURE.md §3.2](TARGET_ARCHITECTURE.md#32-executor-ownership-protocol).
- **Reasoning:** Triggers and runs must survive the desktop window closing. The CLI must still work without the service, for scripting and when offline.
- **Dependencies:** ADR-003, ADR-013.
- **Security:** Local RPC must authenticate the per-user client: socket or pipe permissions plus a token.
- **Migration:** Keep the per-run file locks as a local liveness guard alongside the new database leases.

### ADR-005: Grant model
- **Options**
  - (a) Keep the current binding, where each grant is tied to the exact serialized definition, with one grant of each kind per workflow.
  - (b) Capability-bound grants with canonical capability fingerprints.
  - (c) Per-node grants with no fingerprint.
- **Recommendation:** (b). Specification: [TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants).
- **Reasoning:** Under (a), moving a node invalidates all grants (confirmed by a runtime probe), and a workflow can never hold two folders or two origins. (c) would invalidate on every refactor.
- **Dependencies:** none. Shaped by ADR-001 later.
- **Security:** Adding a node or changing a parameter that affects access must invalidate the grants it touches. Migration must never widen a grant's scope.
- **Migration:**
  - Each existing grant row becomes one capability-bound grant with an identical scope.
  - If it is valid today, meaning the stored definition still equals the saved workflow, it is re-bound to the current fingerprint.
  - If it is stale today, it is migrated as invalid and needs a fresh grant.

### ADR-006: Desktop IPC surface
- **Options**
  - (a) Keep the single `engine_call` command.
  - (b) Scoped commands only.
  - (c) Scoped commands plus native confirmations owned by Rust for sensitive actions.
- **Recommendation:** (c), in two steps: native confirmations for grant and delete actions in B.1, and full scoping in C.
- **Reasoning:** Least privilege. A script injected into the webview must not be able to grant access silently.
- **Dependencies:** ADR-005.
- **Security:** Resolves risk H-1.
- **Migration:** The frontend `api.ts` moves to typed per-command wrappers, and the smoke suite is updated in the same change.

### ADR-007: Expression language
- **Options**
  - (a) A JSONata-like library.
  - (b) A JMESPath implementation plus template interpolation.
  - (c) An embedded evaluator crate.
  - (d) A custom minimal language.
- **Recommendation:** Spike during D and score each option against these criteria: sandboxing, bounded evaluation, error quality, licence, binary size and keeping `{{path}}` backward compatible.
- **Dependencies:** ADR-001.
- **Security:** No I/O, bounded time and memory.
- **Migration:** The existing whole-string `{{a.b}}` form keeps its meaning. Strict mode is opt-in for one minor release, then the default for new workflows.
- **Decision (D, 2026-12-19):** option (d), a custom minimal language. JSONata and JMESPath lack an evaluation budget and need a separate legacy-path layer; evalexpr is AGPL-3.0-only; rhai is a general scripting engine. Scores and limits: [ADR-007.md](../architecture/ADR-007.md).

### ADR-008: Keyring 4 migration
- **Options:** (a) Stay on keyring 3.6.3. (b) Move to `keyring-core` 1.x plus the per-platform store crates.
- **Recommendation:** (b), as its own approved task.
- **Reasoning:** It removes the unmaintained zbus 4 dependency warnings. It is an API migration, not a version bump: keyring 4 is now a sample crate, release 4.1.3 was yanked and some APIs were renamed.
- **Dependencies:** cross-platform keystore CI (ADR-020).
- **Security:** Touches secret storage while the app is running.
- **Migration:** Prove that entries written by 3.6.3 (service `nodin.<profile>`, user `<uuid>`) are readable after the upgrade, on all three operating systems.

### ADR-009: Tracing foundation placement
- **Options:** (a) All observability in K. (b) Minimal tracing in H1 and advanced observability in K.
- **Recommendation:** (b).
- **Reasoning:** G (AI tracing) and H1 (live run events) need it before K.
- **H1 scope:**
  - `tracing` spans and events;
  - rotating JSON log files;
  - a `run_events` table with timestamps and a trace id per run;
  - per-node timing;
  - redaction applied to logs.
- **K scope:** OpenTelemetry export, dashboards, alerting, reports and AI cost dashboards.
- **Dependencies:** ADR-003.
- **Security:** Redaction must be in place from the first log line.
- **Migration:** None.

### ADR-010: Who owns durable waits
- **Recommendation:**
  - **D** defines the semantics of `flow.wait`, which waits until a time or for a named event or token. It adds persisted waiting states (`waiting_timer`, `waiting_event`) and one engine entry point, `resume_wait(run, wait_id, payload)`. D does not run timers.
  - **H1** provides the durable `wakeups` infrastructure: a table, the service timer loop, job enqueue and claiming. It is shared by due waits, interval schedules (migrated from today's `schedules` table) and retry backoff.
  - **E** provides concrete event sources (cron, webhook, poll, filesystem watch). They create runs, or call `resume_wait` for event waits, through the inbox.
- **Until H1:** the existing `flow.delay` stays the only automatic delay. `flow.wait` can be resumed manually, through `n3n runs resume-wait`, and by tests. Nothing is built twice.
- **Dependencies:** ADR-004.
- **Security:** Event-wait tokens are unguessable and scoped to one run.
- **Migration:** The `schedules` table moves into `wakeups` in H1.

### ADR-011: Product maturity tiers
- **Recommendation:**
  - **Tier 1, local-first:** desktop plus CLI plus per-user service on one machine.
  - **Tier 2, supported headless server:** single node, with an API and authentication.
  - **Tier 3, distributed:** PostgreSQL and remote workers, with Kubernetes as optional packaging.
- Tier 1 maturity must not depend on Tier 2 or Tier 3. Tier 3 is optional scope that needs separate owner approval.
- **Security:** Tier 2 and Tier 3 add network attack surface and therefore require J2.
- **Migration:** None.

### ADR-012: AI data-sharing policy
- **Options**
  - (a) Rely on provider credentials and grants.
  - (b) Add data classification, provider trust levels and an explicit `ai.send` authorization.
- **Recommendation:** (b). Specification: [AI_AGENT_ARCHITECTURE.md §3](AI_AGENT_ARCHITECTURE.md#3-data-protection-and-security-model).
- **Reasoning:** Keeping an API key out of prompts does not make workflow data safe to send to a third party.
- **Dependencies:** ADR-005 (grants), ADR-009 (traces).
- **Security:** Central to G.
- **Migration:** None.

### ADR-013: Database ownership and migrations
- **Recommendation:**
  - While the service runs, it is the only writer of run, job and wakeup tables. Clients read through RPC.
  - The in-process fallback writes under the same transaction and lease rules.
  - Each migration runs in one transaction together with its version row.
  - An automatic online backup is taken before each migration.
  - A binary refuses to open a database whose schema version is newer than it knows. The current code has no such check; see risk M-11.
  - Long data migrations use copy-then-swap with progress markers.
- **Security and reliability:** Prevents mixed-version writers and silent downgrade corruption.
- **Migration:** Introduce a `schema_version` check at the next schema change (B.1).

### ADR-014: Blob store
- **Recommendation:**
  - Location: `blobs/sha256/<aa>/<hash>`.
  - Writes go to a temporary file, then fsync, then rename.
  - The hash is verified on every read.
  - Reference counts are kept in SQLite, and garbage collection is driven by retention.
  - `n3n doctor` detects orphaned and missing blobs.
- **Security:** Blobs may hold sensitive data. File permissions are restricted to the user (0600 on Unix, an ACL on Windows). Optional encryption at rest is decided in J2.
- **Dependencies:** ADR-003.

### ADR-015: Plugin signing and trust store
- **Recommendation:**
  - ed25519 signatures over the package manifest and content hash.
  - A local trust store of publisher keys, with trust given explicitly.
  - A local revocation list of keys and packages, checked at install, at load and at run.
  - Revoking a plugin blocks new runs that use it; existing run snapshots stay inspectable.
  - In O, a remotely signed revocation feed.
- **Dependencies:** ADR-001.
- **Migration:** Today's declarative plugins are grandfathered as "local unsigned data-only" plugins and are clearly labelled.

### ADR-016: Network egress and DNS controls
- **Problem:** Today `reqwest` resolves host names at request time. A granted public host name could resolve to a private or link-local address, such as a DNS rebinding target or a cloud metadata IP. This is a theoretical risk (M-10).
- **Recommendation:**
  - Resolve the host name, then check every resolved address against policy, then connect to the checked address, keeping SNI and the Host header.
  - Deny loopback, private, link-local, CGNAT and metadata ranges unless the grant names that host or address explicitly. Numeric loopback stays allowed for local services when the grant names it.
  - Organisation egress allow-lists come in J2.
- **Dependencies:** ADR-005.
- **Migration:** Existing loopback grants (used in tests) stay valid because they name the loopback address explicitly.

### ADR-017: Portable workflow format and credential references
- **Recommendation:**
  - The export envelope contains `formatVersion`, the workflow, a list of required node types with versions, and credential **references** (alias, type, required scopes).
  - Exports contain no secret values, no grants and no local paths. Exporting run history is a separate, explicit action.
  - Import validates the workflow, maps each credential reference to a local credential (or flags it as missing), and requires fresh grants.
- **Phasing:** C defines the format version and credential aliases; M builds the import mapping UI.
- **Security:** Prevents secrets and permission state from leaking through shared files.

### ADR-018: Server-mode API and authentication
- **Recommendation:**
  - `n3n serve --api` is an optional mode on one node.
  - It binds to loopback by default and requires TLS when bound elsewhere.
  - Authentication is a personal token in N1 and OIDC in J2.
  - The desktop stays a single-user client and never opens a listening socket except through the trigger features in E.
- **Dependencies:** ADR-004, ADR-011.

### ADR-019: Local vector store
- **Options:** a SQLite vector extension, an embedded vector index library, or an external service only.
- **Recommendation:** Choose in G after reviewing licence, maintenance, platform builds and security.
- **Dependencies:** ADR-012.

### ADR-020: Cross-platform desktop UI testing
- **Recommendation:**
  - Run the existing in-app smoke suite (`NODIN_SMOKE_REPORT`, which needs no WebDriver) in CI on Linux, Windows and macOS.
  - Use a temporary unlocked keychain on macOS and Xvfb with dbus and gnome-keyring on Linux.
  - Real-input WebDriver testing is optional later: `tauri-driver` on Linux and Windows, and an embedded WebDriver plugin on macOS (documented by Tauri and WebdriverIO as of December 2026).
- **Migration:** None.

### ADR-021: Milestone sequence adjustment
- **Evidence:** J2 (organisations, RBAC, SSO) needs a server API, which the earlier sequence placed later, in N. Release signing depends on external credentials and is a hard prerequisite for macOS OS-automation permissions in L.
- **Recommendation:**
  - Split N into **N1**, the headless server and API (before J2), and **N2**, distributed execution, which absorbs H2 (optional, Tier 3).
  - Run **release signing** as an independent track that starts once the owner supplies credentials.
- Otherwise keep the order B.1 → C → D → H1 → E → J1 → I → F → G → K → L → J2 → M → N → O.

### ADR-022: Plugin SDK licensing and distribution
- **Context:** The workspace is marked `LicenseRef-Proprietary` (Cargo.toml) and `UNLICENSED` (package.json). A third-party ecosystem needs SDK terms that outside developers can accept.
- **Options:** a permissively licensed SDK with a proprietary core; a source-available SDK; private SDKs for partners only.
- **Recommendation:** Owner business decision before the SDK is published in C. There is no technical default.

### ADR-023: Supply-chain controls
- **Recommendation:**
  - **In C:**
    - `cargo-deny` checks of sources and licences alongside the existing `cargo audit`;
    - checks that the npm lockfile and dependency versions stay pinned;
    - an SBOM (CycloneDX) generated per build and attached as a CI artifact.
  - **In the signing track:** release provenance attestations (SLSA-style).
  - **In O:** reproducible-build investigation.
- **Security:** Reduces the risk of a dependency compromise reaching the bundled webview (see H-1).
