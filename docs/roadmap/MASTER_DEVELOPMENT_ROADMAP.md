# nodin master development roadmap

**Status:** Proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed.
- Every milestone needs explicit owner approval before work starts.
- Every structural choice is a **Proposed** decision in [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md).
- There are no dates or effort figures. Complexity is qualitative: Low, Medium, High or Very High.

**Inputs:**
- [FULL_CAPACITY_GAP_ANALYSIS.md](FULL_CAPACITY_GAP_ANALYSIS.md) (current state)
- [TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md) (design)
- [SECURITY_AND_RELIABILITY_ROADMAP.md](SECURITY_AND_RELIABILITY_ROADMAP.md) (risks)
- [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md) (acceptance criteria, cited by ID, for example LF-3)

## 1. Sequence

**Preserved order:** B.1 → C → D → H1 → E → J1 → I → F → G → K → L → J2 → M → N → O.

**Proposed adjustment (ADR-021, needs owner approval):**
- **N is split.**
  - **N1** (supported headless server, Tier 2) moves ahead of J2, because J2's organisations, RBAC and SSO need a server API to protect.
  - **N2** (distributed execution, Tier 3: PostgreSQL and remote workers, absorbing the former H2) stays near the end and is **optional scope**.
- **Release signing** becomes an independent track (**S**). It can start as soon as the owner supplies signing credentials. It is a hard prerequisite for the macOS adapters in L and for O.

**Resulting order:** B.1 → C → D → H1 → E → J1 → I → F → G → K → L → N1 → J2 → M → N2 (optional) → O, with S running in parallel.

```mermaid
flowchart TD
  B1["B.1 Stabilisation"] --> C["C Registry and capability model"]
  C --> D["D Control flow, expressions, wait semantics"]
  C --> H1["H1 Local runtime and tracing foundation"]
  D --> H1
  H1 --> E["E Triggers and event sources"]
  C --> J1["J1 Credentials and OAuth"]
  C --> I["I Data and code sandbox"]
  D --> I
  H1 --> I
  J1 --> F["F Integration ecosystem"]
  C --> F
  I --> F
  E -.->|"soft: trigger integrations"| F
  F --> G["G AI and agents"]
  I --> G
  D --> G
  H1 --> G
  H1 --> K["K Advanced observability"]
  G -.->|"soft: AI cost views"| K
  C --> L["L OS automation"]
  H1 --> L
  I --> L
  S["S Signing track (independent)"] --> L
  H1 --> N1["N1 Headless server (Tier 2)"]
  K -.->|"soft"| N1
  N1 --> J2["J2 Governance and organisations"]
  D --> M["M Collaboration and lifecycle"]
  J2 --> M
  M --> N2["N2 Distributed (Tier 3, optional)"]
  F --> O["O Marketplace and maturity"]
  S --> O
  C --> O
```

Solid arrows are hard dependencies. Dashed arrows are soft dependencies.

## 2. Dependency register

- **Hard:** the milestone cannot meet its acceptance criteria without this.
- **Soft:** improves the milestone or avoids rework, but is not blocking.
- **Optional enhancement:** may be deferred.

| Milestone | Hard dependencies | Soft dependencies | Optional enhancements | Decisions needing approval first |
|---|---|---|---|---|
| B.1 | PR #9 merged | none | Real-input WebDriver tests (ADR-020) | ADR-005, ADR-006 (confirmations), ADR-013 (version gate), ADR-020 |
| C | B.1 (grant model, smoke tests in CI) | none | Remote plugin index (O) | ADR-001, ADR-002 (direction), ADR-006 (scoping), ADR-015, ADR-017 (format), ADR-022, ADR-023 |
| D | C (registry, schemas) | none | Visual expression debugger | ADR-007, ADR-010 |
| H1 | C; D (the scheduler must understand loops, error ports and wait states) | none | Automatic recovery of idempotent runs (policy flag) | ADR-003, ADR-004, ADR-009, ADR-013, ADR-014 |
| E | H1 (service, wakeups, queue, inbox); C; D (`resume_wait` for event waits) | none | Public relay or tunnel | none new (ADR-016 if webhooks call out) |
| J1 | C (credential types declared by nodes) | B.1 keystore tests in CI (needed for ADR-008) | Keyring 4 migration (ADR-008) | ADR-008 |
| I | C (runtime kinds); D (expressions); H1 (blob store, budgets) | none | Python and TypeScript component toolchains | ADR-002 (build) |
| F | C; J1; I (binary data and blobs) | E (trigger-based integrations); H1 tracing | Community catalogue | ADR-016 |
| G | F (HTTP v2, provider credentials, egress controls); I; D; H1 (tracing foundation) | K (dashboards) | Multi-agent patterns | ADR-012, ADR-019 |
| K | H1 (run events, tracing) | G (AI cost metrics) | Hosted dashboards | none |
| L | C; H1 (service); I (process runner); S (macOS permission prompts need signed builds) | none | Wayland input automation where the compositor allows it | none new |
| N1 | H1 | K | Container image | ADR-018 |
| J2 | N1 (server API); K (audit export) | none | External secret managers | ADR-018 (OIDC) |
| M | D (sub-workflows); J2 (multi-user parts only) | none | Single-user version diff and rollback can ship earlier, after H1 | ADR-017 (import mapping) |
| N2 (optional) | M; J2; H1 claim protocol | none | Kubernetes manifests | ADR-011 (Tier 3 scope) |
| O | C; F; S | N1 (hosted index service) | Reproducible builds | ADR-022 |
| S | Owner supplies signing credentials | none | none | none |

## 3. Milestones

Every milestone shares this definition of done:
- CI green on all four targets.
- Dependency audits at zero vulnerabilities.
- The desktop smoke suite (in CI from B.1) extended to cover the milestone.
- Docs, RUST-STATUS, MILESTONES and CHANGELOG updated.
- A reviewed PR merged with owner approval.
- The relevant acceptance criteria demonstrated with evidence.

### Milestone B.1: stabilisation of Milestone B

**Objective.** Close the weaknesses confirmed in Milestone B and the most damaging permission flaw before adding any new capability.

**Features**
- Capability-bound grants with several grants per workflow (ADR-005, [TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants)).
- Native confirmations for granting and deleting (ADR-006, first step).
- A database schema-version gate (ADR-013).
- A Rust-mediated close and quit guard that covers both unsaved edits and active runs.
- The desktop smoke suite running in CI on three operating systems (ADR-020).
- A focus trap in dialogs.
- Live run refresh, by polling while runs are active.
- Confirmation before Backspace deletes a node that has connections.
- An audit-events table holding grant events only.

**Engine.** Grant migration; `grants` read API; audit events; version gate.

**Frontend.** Close dialog, focus management, polling, confirmations.

**CLI.** Grant commands accept several grants and list them by id. `n3n doctor` checks database integrity, schema version and keyring reachability.

**Security.** Removes grant fatigue (H-2), partly addresses H-1, and closes the downgrade risk (M-11). The migration must never widen a grant.

**Tests**
- Migration tests from schema 6.
- A "never wider" property test.
- Fingerprint tests: layout edits keep grants, access changes invalidate them.
- Smoke checks for the close guard.
- Smoke tests on four CI targets.
- Version-gate test.

**Acceptance criteria**
- The audit probe passes: moving a node keeps grants valid.
- Two folder grants work in one workflow.
- Closing with unsaved edits prompts on all three operating systems.
- The smoke suite passes in CI on four targets.
- An older binary refuses to open a newer database.
- This milestone partly satisfies LF-10 (native confirmations), LF-12, LF-14 and LF-16.

**Risks.** macOS keychain prompts in CI; correctness of the grant migration.

**Complexity.** Medium.

### Milestone C: unified node registry, plugin SDK v2 and capability model

**Objective.** One registry through which every node is declared, validated, documented, authorised and executed.

**Features**
- `NodeDescriptor` and `NodeHandler` interfaces; the 13 built-in node types ported without behaviour change.
- JSON Schema for parameters and outputs; forms generated from schemas, with hand-written forms kept as overrides.
- Versioned node types (`type@version`), pinned in run snapshots.
- Capability declarations feeding the capability fingerprint.
- Plugin manifest v2, with signed packages, a trust store and a local revocation list (ADR-015).
- Scoped desktop IPC that replaces `engine_call` (ADR-006).
- The portable export format version and credential aliases (ADR-017).
- Supply-chain controls: `cargo-deny` and SBOM (ADR-023).
- A WASM runtime spike, delivered as a decision record only.

**Engine.** Registry module; dispatch through handlers; schema validation; unversioned types resolve to `@1`.

**Frontend.** Catalogue from the registry; schema forms; capability prompts.

**CLI.** `n3n nodes list` and `n3n nodes describe`; `plugins install` verifies signatures; `plugins revoke` and `n3n trust` manage the trust store.

**Security.** Resolves H-1. Signature and revocation checks. Plugins cannot raise their own capabilities.

**Tests**
- Every existing engine test passes unchanged.
- Registry, schema, signature and revocation tests.
- IPC scoping tests.
- An export-format test confirming that no secrets or grants are exported.

**Acceptance criteria**
- The registry serves all 13 built-in node types with identical outputs on the existing fixtures.
- A new built-in node needs changes in one module only.
- `engine_call` is gone.
- Satisfies DE-1, DE-3, LF-10 and LF-11 (excluding release SBOM publication, which completes in S), completes LF-12, and satisfies the type-pinning part of DE-2.

**Risks.** Schema expressiveness; keeping form parity.

**Complexity.** High.

### Milestone D: workflow intelligence, expressions and wait semantics

**Objective.** Real control flow, a safe expression language, and the *semantics* of durable waits.

**Features**
- Expression language (ADR-007).
- `logic.if` operators and groups; `logic.switch`; `flow.loop` (scoped, bounded); `flow.merge` modes.
- An `error` port and error handlers.
- `flow.subworkflow`, pinned to a version.
- Set-variable node; per-node timeout; retry classification.
- **`flow.wait` semantics and persisted waiting state, plus `resume_wait`** (ADR-010).
- No timer infrastructure: that belongs to H1.

**Engine.** Evaluator; scoped sub-graph execution; error routing; wait states.

**Frontend.** Condition builder; loop scope; error edges; expression editor with preview; wait configuration.

**CLI.** `n3n expr eval`; `n3n runs resume-wait`.

**Security.** Evaluation is bounded and has no I/O. Wait tokens are unguessable and scoped to one run.

**Tests**
- A property-test suite for the evaluator.
- Control-flow engine tests.
- Recovery inside loops.
- Persistence of wait state and resume across process restarts, resumed explicitly.

**Acceptance criteria.** LF-1 and LF-5. The existing examples produce identical results.

**Risks.** The choice of expression language; checkpoint semantics inside loops.

**Complexity.** High.

### Milestone H1: local runtime foundations and tracing foundation

**Objective.** A reliable, parallel, observable local executor owned by the per-user service.

**Features**
- Normalized storage and blobs (ADR-003, ADR-014).
- A database thread.
- Ready-queue parallel scheduler with resource budgets.
- Jobs table, atomic claiming, leases with heartbeats, and the in-process fallback ([TARGET_ARCHITECTURE.md §3.2](TARGET_ARCHITECTURE.md#32-executor-ownership-protocol), ADR-004).
- The **wakeups** infrastructure: due waits, interval schedules migrated from `schedules`, and retry backoff.
- Graceful drain.
- Database reliability rules (ADR-013): migration backups, copy-then-swap, `n3n backup` and `n3n restore`, retention sweep.
- **Tracing foundation** (ADR-009): `tracing`, rotating JSON logs with redaction, `run_events`, per-node timing, trace id.
- Run event stream to clients, which fixes live refresh properly.
- Paged history.

**Engine.** `Store` abstraction (SQLite only); scheduler; jobs; wakeups; tracing.

**Frontend.** Live run view; paged history; service status banner.

**CLI.** `n3n service status|install|uninstall`; `runs list --before --limit`; `runs prune`; `backup` and `restore`.

**Security.** Local RPC authentication (file permissions plus token). Redaction applies to logs from the first line.

**Tests**
- Lossless migration of the old JSON runs.
- The checkpoint benchmark (LF-3).
- The parallel benchmark (LF-2).
- Randomized kill tests (LF-4).
- Lease and duplicate-prevention tests across processes (LF-9).
- Backup and restore round trip (LF-15).
- Log redaction (LF-13).

**Acceptance criteria.** LF-2, LF-3, LF-4, LF-9, LF-13 (foundation) and LF-15; completes DE-2 (run pins); the live-refresh part of LF-16. Closing the desktop leaves no interrupted runs while the service is running.

**Risks.** Data migration; keeping the offline mode.

**Complexity.** Very High.

### Milestone E: triggers and event sources

**Objective.** Concrete trigger sources and event ingestion on top of H1's infrastructure.

**Features**
- Cron with time zones, built on wakeups.
- Desktop scheduling UI.
- Local webhook listener.
- Polling with cursors.
- Filesystem watch inside granted folders.
- `event_inbox` with deduplication and dead-letter handling.
- Activation lifecycle.
- Event-wait delivery through `resume_wait`.
- No new timer or queue mechanism.

**Engine.** Trigger manager in the service; inbox.

**Frontend.** Trigger configuration; activation toggle; event log; dead-letter view.

**CLI.** `workflow activate|deactivate`; `events list|retry`.

**Security.** Listening sockets: authentication, rate and size limits, loopback by default.

**Tests.** Cron property tests; webhook authentication and replay; deduplication; kill test with pending events.

**Acceptance criteria.** LF-6, LF-7 and LF-8.

**Risks.** Platform service registration; network exposure.

**Complexity.** High.

### Milestone J1: credentials and OAuth

**Objective.** The authentication types that integrations need.

**Features**
- Credential types: API key (header or query), Basic, OAuth 2.0 authorization code with PKCE (system browser plus loopback redirect, RFC 8252), client credentials.
- Token refresh with locking.
- Credential tests; rotation reminders.
- Credential aliases for portable references (ADR-017).
- Optional ADR-008 (keyring 4).

**Engine.** Credential type registry; refresh service.

**Frontend.** Connect flows.

**CLI.** `credentials connect`.

**Security.** Refresh tokens are stored only in the keyring. PKCE and state parameter. Loopback redirect safety.

**Tests.** Mock authorization server; refresh-race tests.

**Acceptance criteria.** INT-4.

**Complexity.** Medium.

### Milestone I: data and developer extensibility

**Objective.** Real data processing and safe custom code.

**Features**
- Binary data and streaming.
- CSV, XML and XLSX.
- JSON transforms and JSONPath; batch and paginate helpers.
- **WASM code node**; **process runner** behind its own grant, with per-OS isolation ([TARGET_ARCHITECTURE.md §6](TARGET_ARCHITECTURE.md#6-code-execution-sandbox)).
- Sandbox CPU, memory and time budgets.

**Engine.** Blob-aware outputs; sandbox hosts.

**Frontend.** Code editor; data previews.

**CLI.** `n3n sandbox test`.

**Security.** Sandbox escape is the main threat. Fuzz the host functions.

**Tests.** The hostile-module suite and process isolation matrix (DE-4, DE-5); streaming benchmark (DE-6).

**Acceptance criteria.** DE-4, DE-5 and DE-6.

**Risks.** Maturity of the Python and TypeScript component toolchains; macOS isolation is weak.

**Complexity.** Very High.

### Milestone F: integration ecosystem

**Objective.** A solid generic layer, followed by the valuable integration families.

**Features**
- HTTP v2 with egress and DNS controls (ADR-016) and rate limiting per origin and per credential.
- GraphQL.
- Declarative API wrappers.
- Wave-1 families ([INTEGRATION_ECOSYSTEM_ROADMAP.md](INTEGRATION_ECOSYSTEM_ROADMAP.md)).
- Compatibility and deprecation policy.

**Engine.** None beyond the registry, except egress checks and rate limiting.

**Frontend.** Catalogue categories.

**CLI.** Catalogue commands.

**Security.** Grants derived from declared origins; DNS-rebinding defence.

**Tests.** Fixture contract tests; egress tests (private, metadata and rebinding addresses); rate-limit tests.

**Acceptance criteria.** INT-1, INT-2, INT-3 and INT-5.

**Risks.** Maintenance burden; API drift.

**Complexity.** High, ongoing.

### Milestone G: AI and agent orchestration

**Objective.** AI nodes that work with any provider, governed agents, and data protection. Design: [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md).

**Features**
- Provider abstraction and provider trust levels.
- Data classification and the `ai.send` authorization (ADR-012).
- Redaction.
- AI nodes; bounded agent; MCP client and server with trust isolation.
- Memory and RAG (ADR-019).
- Budgets.
- Evaluation datasets and regression tests.
- Trace retention.

**Engine.** Agent loop as a node; tool calls run as child node executions; policy checks.

**Frontend.** Agent configuration; tool picker; trace viewer; data-sharing prompts.

**CLI.** `ai providers`, `agent run`, `ai eval`.

**Security.** Prompt injection, data leakage and MCP trust (see the AI document, §3).

**Tests.** Mock provider; canary-data leakage tests; permission denials; budgets; evaluation regression gate.

**Acceptance criteria.** AI-1 to AI-7.

**Risks.** Provider churn; quality of evaluation.

**Complexity.** Very High.

### Milestone K: advanced observability

**Objective.** Complete observability on top of the H1 foundation.

**Features**
- OpenTelemetry export.
- Run search; dashboards; failure notifications; health endpoint.
- Resource metrics; report export; AI cost dashboards.
- Exportable audit trail.

**Tests.** OpenTelemetry against a local collector; notification delivery; redaction.

**Acceptance criteria.** LF-13 (completed) and LF-17.

**Complexity.** Medium.

### Milestone L: native desktop and OS automation

**Objective.** OS automation within a consent model.

**Features**
- Per-platform adapter families with OS-permission onboarding, as listed in [FULL_CAPACITY_GAP_ANALYSIS.md](FULL_CAPACITY_GAP_ANALYSIS.md#audit-l-native-desktop-and-os-automation).
- Per-workflow grants that name target applications.
- Approval before first use.

**Security.** High-risk capability; audit events; macOS needs signed builds (S).

**Tests.** CI where hosted runners allow it. Manual protocols, documented honestly, elsewhere.

**Acceptance criteria.** LF-19.

**Complexity.** Very High.

### Milestone N1: supported headless server (Tier 2)

**Features**
- `n3n serve --api` with token authentication (ADR-018); TLS when not bound to loopback.
- Container image.
- Server documentation.
- An API that matches CLI capabilities.

**Acceptance criteria.** SV-1 and SV-2.

**Complexity.** High.

### Milestone J2: governance and organisations (Tier 2)

**Features**
- Users, workspaces and RBAC.
- OIDC SSO, with MFA delegated to the identity provider.
- Organisation policies: allowed node types, egress allow-lists, AI provider allow-lists.
- External secret managers.
- Encryption at rest.
- Audit export.

**Acceptance criteria.** SV-3 and SV-4.

**Complexity.** Very High.

### Milestone M: collaboration and workflow lifecycle

**Features**
- Version list, diff and rollback.
- Environments with promotion.
- Git sync.
- Comments; templates; sub-workflow library.
- Import mapping UI (ADR-017).

**Acceptance criteria.** LF-18 and SV-5.

**Complexity.** High.

### Milestone N2: distributed execution (Tier 3, optional)

**Features**
- A PostgreSQL `Store`.
- Remote workers using the H1 claim and lease protocol over the network.
- Kubernetes manifests (packaging only).

**Acceptance criteria.** DX-1 and DX-2.

**Complexity.** Very High. This milestone is not needed for Tier 1 or Tier 2 maturity (ADR-011).

### Milestone O: marketplace, ecosystem and product maturity

**Features**
- Signed plugin index, publisher verification and a remote revocation feed.
- Ratings and reports.
- Onboarding; template gallery.
- Editor productivity: undo/redo, copy/paste, multi-select, auto-layout, keyboard-operable connection editing.
- n8n import converter (best effort).
- Generated documentation site.
- WCAG 2.2 AA audit.

**Acceptance criteria.** DE-7, DE-8 and LF-20.

**Complexity.** High.

### Track S: release signing (independent)

**Features**
- Code signing for Windows; signing and notarization for macOS; Linux package signatures.
- Tauri updater with signed manifests.
- Release provenance attestations (ADR-023).

**Hard dependency.** The owner supplies credentials (recorded as blocked in RUST-STATUS).

**Acceptance criteria.** LF-21; completes LF-11 (SBOM and attestations published per release).

## 4. Where the new architecture requirements are placed

| Requirement | Milestone | Reference |
|---|---|---|
| Workflow versioning and reproducible execution | C (type pins), D (expression version), H1 (run pins), M (diff and rollback) | [TARGET_ARCHITECTURE.md §8.1](TARGET_ARCHITECTURE.md#81-workflow-versioning-and-reproducible-execution) |
| Resource budgets per run and node | D (node timeout), H1 (budgets), I (sandbox), G (tokens and cost) | TARGET_ARCHITECTURE.md §3.3 |
| Integration rate limiting | F (engine token buckets), H1 (backpressure) | TARGET_ARCHITECTURE.md §7.3 |
| Plugin revocation and trust-store management | C (local), O (remote feed) | ADR-015 |
| Supply-chain security | C (`cargo-deny`, SBOM), S (attestations), O (reproducibility study) | ADR-023 |
| Network egress and DNS-resolution controls | F (engine), J2 (organisation policy) | ADR-016 |
| Model evaluation and regression testing | G | [AI_AGENT_ARCHITECTURE.md §6](AI_AGENT_ARCHITECTURE.md#6-evaluation-and-regression-testing) |
| Portable export and import | C (format), M (import mapping) | ADR-017 |
| Credential-reference portability | J1 (aliases), M (mapping) | ADR-017 |
| Integration compatibility and deprecation | F (policy), O (enforcement in the index) | [INTEGRATION_ECOSYSTEM_ROADMAP.md §6](INTEGRATION_ECOSYSTEM_ROADMAP.md#6-compatibility-versioning-and-deprecation-policy) |

## 5. Immediate next steps (after PR #9)

| # | Action | Kind | Why it comes at this point |
|---|---|---|---|
| 1 | Owner review of this revised planning package, and decisions on ADR-005, ADR-006, ADR-011, ADR-013, ADR-020 and ADR-021 | Governance | B.1 cannot start without them |
| 2 | Owner review and merge of PR #9 | Process | B.1 builds on the Milestone B editor |
| 3 | B.1: capability-bound grants, schema-version gate and native confirmations | Essential foundation and security | Every later capability depends on the grant model, and the cost of migrating grants grows over time |
| 4 | B.1: desktop smoke suite in CI on Windows, macOS and Linux | Verification foundation | Every later UI change needs evidence on Windows and macOS |
| 5 | B.1: close and quit guard with an active-run warning; focus trap; live refresh | Usability and data safety | Cheap fixes for defects confirmed during the Milestone B review |

New capabilities (C onward) start only after these steps are complete. The order runs from foundations to capabilities. Fixing the permission model and the verification gap after integrations exist would cost more and risk security regressions.

Correction recorded on 2026-12-19: an earlier note said macOS has no WebDriver for Tauri. Tauri and WebdriverIO document an embedded WebDriver plugin for macOS. ADR-020 still recommends starting with the in-app suite.
