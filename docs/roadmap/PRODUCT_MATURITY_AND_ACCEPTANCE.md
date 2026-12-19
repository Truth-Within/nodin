# Product maturity and full-capacity acceptance criteria

**Status:** Planning proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed.

The ratings rest on the evidence in [FULL_CAPACITY_GAP_ANALYSIS.md](FULL_CAPACITY_GAP_ANALYSIS.md) and describe `main` (a43df1d) together with PR #9 (head 4e95970), which is not yet merged.

Milestones are defined in [MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md). Deployment tiers are defined in the terminology table and §3.5 of [TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md#35-later-tiers), and in ADR-011.

**Nothing in this document is claimed as achieved unless §3 cites evidence for it.**

## 1. Maturity assessment

Scale:
- **None:** the capability is absent.
- **Emerging:** pieces exist and are not dependable.
- **Developing:** usable with known gaps.
- **Established:** dependable for its intended audience.
- **Leading:** a differentiator.

| Dimension | Rating | Evidence | What moves it up |
|---|---|---|---|
| Prototype maturity | **Established** | 40 Rust tests, 11 frontend tests and 22 desktop smoke checks pass (smoke checks run locally on Linux only). CI on 4 targets with dependency audits. The docs separate claims from evidence. | Not needed: this is the ceiling for a prototype |
| Individual-user readiness (technical users) | **Developing** | Local workflows, a visual editor, forms, retries, approvals and reviewed recovery work. Gaps: 13 node types; equality-only IF; no loops or parallelism; desktop has no triggers; grants go stale after layout edits; no undo; no close guard; packages are unsigned. | B.1, D, E |
| Individual-user readiness (non-technical users) | **Emerging** | Few integrations, no templates or onboarding, unsigned installers | F, O, S |
| Developer readiness | **Emerging** | Data-only plugin SDK; no node registry, schemas or code nodes; no API | C, I |
| Local production reliability (Tier 1) | **Emerging** | Saves state after each node and supports reviewed resume. Execution is in-process only, scheduling is sequential, there is no queue or service ownership, and storage costs grow with the square of the node count. | H1, E |
| Server and enterprise readiness (Tier 2) | **None** | Single user; no RBAC, SSO, server API or audit trail | N1, J2, M |
| Distributed execution (Tier 3, optional) | **None** | Not required for Tier 1 or Tier 2 (ADR-011) | N2, only if the owner approves it |
| Ecosystem readiness | **None** | No marketplace, no third-party code plugins, no signed packages | C, F, O |
| Security posture (for its scope) | **Developing** | Capability-based files, origin-scoped HTTP, OS keyring, data-only plugins, CSP, 0 known vulnerabilities. Weaknesses: broad IPC (H-1), exact-definition grant binding (H-2), no schema-version gate (M-11), theoretical DNS rebinding (M-10). | B.1, C, F |
| Local-first and desktop differentiation | **Developing** | Native desktop and CLI share one engine; works offline | E (local triggers), L (OS automation) |

## 2. Full-capacity acceptance criteria

### 2.0 Rules that apply to every criterion

- **Evidence:** a criterion is met only when an automated test in CI, or a recorded and dated manual protocol where the text says so, demonstrates it on the stated platforms. A test that exists but has not run in CI does not count.
- **Platforms:** "all three operating systems" means the hosted CI runners for Linux (Ubuntu), Windows and macOS.
- **Delivery terminology:**
  - *At-least-once delivery:* an event or job may be delivered more than once and is never silently lost.
  - *Effectively-once processing:* at-least-once delivery combined with deduplication by key, so each accepted event creates at most one run.
  - nodin never claims **exactly-once side effects** for external systems. Non-idempotent side effects after a crash need reviewed recovery unless the node is declared idempotent or uses an idempotency key.
- **Reproducibility:** randomized tests record their seeds in the CI log. A failing seed must reproduce the failure locally with `--seed`.
- **Benchmarks:** run on the CI runner class named in the test. Results are recorded as CI artefacts. Timing thresholds use the median of 5 runs.

Criteria are grouped by maturity level. A level is reached when every criterion in its group is met. Tier 1 (local-first) maturity does **not** require Tier 2 or Tier 3 criteria.

### 2.1 Local-first production maturity (Tier 1)

**Workflow engine**

**LF-1** (Milestone D): Control flow.
- The engine executes:
  - IF with operators and groups;
  - switch;
  - bounded loops;
  - merge in its four modes;
  - error ports;
  - version-pinned sub-workflows;
  - `flow.wait` with persisted state.
- Each family has at least one engine test of its success path and one of its failure path.
- Each family has a desktop smoke check.

**LF-2** (H1): Parallelism and resource budgets.
- At a concurrency limit of 10, a workflow with 10 independent branches, each a 1-second delay, finishes in under **1.5 s**.
- At a limit of 2, the same workflow finishes in **4.5–6 s**.
- A run that exceeds its configured wall-clock, node-count or output-size budget is stopped with a `budget_exceeded` error, recorded in history.

**LF-3** (H1): Constant-cost checkpoints.
- For workflows of N = 50, 100, 200 and 500 nodes, each producing 2 KiB of output, a benchmark records two values at each checkpoint k: bytes written to the database and elapsed checkpoint time.
- Bytes per checkpoint must not depend on k: the value at any k stays within **±20 %** of the median for that N.
- The p95 checkpoint time at k = N must be within 2× the p95 at k = 1.

**LF-4** (H1): Crash consistency.
- A randomized kill test runs **at least 200 iterations per operating system**. Each iteration kills the executor process at a random point, using a recorded seed.
- After each restart, every one of these must hold:
  - `PRAGMA integrity_check` returns `ok`;
  - every node recorded as completed before the kill has its output intact;
  - a side-effect counter node shows that **no completed node ran again**;
  - nodes declared idempotent resume automatically, and all others wait for review;
  - the run reaches a terminal or review-required state within 10 s.

**LF-5** (D): Expression language safety.
- The expression language has no I/O functions.
- Evaluations that exceed the step or time limit stop with an error.
- In strict mode, missing paths are errors.
- A property-test suite of at least 10,000 generated cases per CI run finds no panic or limit escape.

**Triggers and runtime**

**LF-6** (E): Background triggers.
- Cron (with time zones and a daylight-saving-time test), webhook, polling, filesystem-watch and event-wait triggers fire in the background service while the desktop app is closed.
- One end-to-end test per trigger kind passes on all three operating systems.

**LF-7** (E): Webhook durability.
- An accepted webhook event is committed before the HTTP acknowledgement is sent.
- Kill tests prove:
  - at-least-once delivery;
  - effectively-once processing by key (duplicate sends create one run);
  - no event lost after acknowledgement, over at least 100 kill iterations.

**LF-8** (E, on the H1 queue): Concurrency and dead letters.
- Global and per-workflow concurrency limits hold under a load test with at least 50 queued jobs.
- Jobs that exhaust their attempts reach `dead_letter`.
- The UI and the CLI can list dead-lettered jobs and retry them.

**LF-9** (H1): Single ownership.
- Desktop, CLI and service never execute the same run at the same time.
- A test across processes starts 3 competing executors on 100 runs and observes 0 duplicate claims.
- An executor killed while holding a lease has its runs taken over within lease length L + heartbeat interval.

**Security**

**LF-10** (C; B.1 adds native confirmations): Scoped IPC.
- The desktop exposes only scoped commands. `engine_call` is removed.
- Granting access, revealing or deleting credentials, and deleting data each need a confirmation owned by Rust.
- A test injects script into the web view and proves it cannot grant access without user interaction.

**LF-11** (C, then S): Supply chain.
- `npm audit` and `cargo audit` report 0 vulnerabilities.
- Every informational warning is either resolved or has a written, dated rationale with a review date.
- `cargo-deny` checks licences and sources.
- Each release publishes an SBOM.

**LF-12** (B.1, completed in C): Capability-bound grants.
- Grants are bound to capability fingerprints ([TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants)).
- Tests prove that grants stay valid after layout, label and description edits.
- Tests prove that grants become invalid after changes to path, URL origin, method class, credential alias or capability set.
- A property test proves that migrating grants from exact-definition binding never widens access.
- A single workflow holds several grants.

**LF-13** (H1, completed in K): Redaction.
- Known secret values and canary strings never appear in logs, traces, run events, exports or crash reports.
- The redaction suite covers every sink.

**LF-14** (B.1 events; K export): Audit log.
- Every event that grants or revokes access, changes a credential, installs or revokes a plugin, or deletes data writes an append-only audit record.
- Tests prove each event type writes a record and that records cannot be updated through the API.
- The log can be exported (K).

**Operations and data**

**LF-15** (H1): Data reliability.
- Run history is paged with no hard cap.
- Retention policies are enforced by a sweep, and the sweep is tested.
- `n3n backup` and `n3n restore` round-trip a database with runs and blobs, verified by a content hash.
- An interrupted migration restores from its automatic backup.
- An older binary refuses to open a newer schema.

**LF-16** (B.1 partly; live refresh in H1): Verified desktop.
- The desktop smoke suite runs in CI on Linux, Windows and macOS for every PR.
- Closing with unsaved edits or active runs prompts the user.
- Dialogs trap focus.
- The run view refreshes live.

**LF-17** (K): Operational visibility.
- OpenTelemetry export is verified against a local collector in CI.
- Failure notifications reach the OS notifier or a notifier node within a configured delay (tested with a 5 s delay limit).
- The audit trail and run reports can be exported.

**LF-18** (M; format in C): Lifecycle and portability.
- Version list, diff and rollback work, and rollback writes an audit event.
- A workflow export and import round-trips with credential aliases intact.
- A test confirms the export contains **no secrets and no grants**.
- Importing into a store without the matching credential types flags the missing aliases.

**LF-19** (L): OS automation.
- OS automation adapters exist for all three operating systems.
- Each adapter refuses to act without a grant that names the target application (tested).
- Each adapter documents its OS-permission onboarding.
- Where hosted CI cannot run an adapter, a dated manual protocol records the result.

**LF-20** (O): Editor productivity and accessibility.
- The editor provides undo/redo, copy/paste, multi-select, auto-layout and keyboard-operable connection editing.
- axe-core reports **0 serious or critical violations** on these screens:
  - workflow list;
  - editor;
  - node form;
  - run inspector;
  - credentials;
  - grants;
  - settings.
- A scripted keyboard-only task (create, connect, configure, run and inspect a 3-node workflow) completes in CI.
- A manual screen-reader protocol is recorded on NVDA (Windows), VoiceOver (macOS) and Orca (Linux).
- A WCAG 2.2 AA audit is recorded, with every failure fixed or holding a dated exception.

**LF-21** (S): Signed releases.
- Release installers are signed, and macOS builds are notarized.
- The updater refuses an unsigned or tampered manifest (tested).
- Each release publishes checksums and provenance attestations.

### 2.2 Developer ecosystem maturity

**DE-1** (C): Node registry.
- All built-in nodes are served by the registry.
- Each node has a JSON Schema, a generated form (or a hand-written override) and generated documentation.
- The 13 existing node types give identical outputs on the existing fixtures.

**DE-2** (C; run pins in H1): Reproducible runs.
- Node types are versioned as `type@version` and pinned in run snapshots, together with the expression-language version.
- Re-running a historical run snapshot after a minor engine upgrade gives the same outputs on the deterministic fixture set.

**DE-3** (C): Plugin trust.
- Plugins are signed.
- The engine refuses (tested):
  - unsigned plugins, unless the user explicitly trusts them in development mode;
  - tampered plugins;
  - plugins whose key has been revoked;
  - plugins on the local revocation list.
- The trust store can be listed and edited from the CLI.

**DE-4** (I): WASM sandbox.
- A hostile-module suite passes on all three operating systems:
  - an infinite loop is stopped within its time limit + 100 ms;
  - excess memory traps at its limit;
  - file, socket and environment access is denied without a grant;
  - a fuzz test with at least 1,000 cases per CI run finds no host panic.

**DE-5** (I): Process-runner isolation.
- The process runner needs its own `process.execute` grant.
- A per-OS isolation matrix ([TARGET_ARCHITECTURE.md §6](TARGET_ARCHITECTURE.md#6-code-execution-sandbox)) is tested on each operating system. For each OS it covers:
  - working-directory confinement;
  - removal of environment variables;
  - timeout and kill of the process tree;
  - output limits.
- Isolation that an OS cannot provide is documented as such and is not claimed.

**DE-6** (I): Streaming data.
- A 1 GiB binary file passes through a read, transform and write workflow.
- Peak resident memory stays under 256 MiB.
- The output's content hash is verified.

**DE-7** (O): Marketplace.
- A signed plugin index with publisher verification works.
- The remote revocation feed is checked at install and at startup. A revoked package is disabled within one check (tested).

**DE-8** (O): SDK and documentation.
- The SDK template, `n3n plugin test` and `n3n plugin pack --sign` work.
- In CI, a new plugin built from the template passes its fixture tests.
- The generated documentation site is published.
- The compatibility policy is enforced at install.

### 2.3 AI and integration maturity

**Integrations**

**INT-1** (F): Integration families.
- At least **25 integration families** are available, as defined in [INTEGRATION_ECOSYSTEM_ROADMAP.md §4](INTEGRATION_ECOSYSTEM_ROADMAP.md#4-proposed-catalogue-and-priorities). They must include all 12 wave-1 families.
- Each family has at least one node, a credential type where applicable, generated documentation, offline fixture tests, a named maintainer and a compatibility range.

**INT-2** (F): Egress controls.
- Egress and DNS controls block, with a test for each:
  - loopback, private, link-local and metadata addresses (unless granted by name);
  - DNS rebinding between check and connect (simulated by a test resolver);
  - redirects that leave the grant set.

**INT-3** (F): Rate limiting.
- Per-origin and per-credential rate limits hold under load with a tolerance of +5 %.
- `Retry-After` is honoured.
- Rate-limited jobs are rescheduled. They do not fail.

**INT-4** (J1): OAuth.
- OAuth 2.0 authorization code with PKCE, and client credentials, work with token refresh under concurrency (one refresh for 10 parallel callers).
- A mock-provider test runs in CI. One live sandbox test runs on demand, with its result recorded.

**INT-5** (F): Compatibility and deprecation.
- Installing an incompatible package is refused.
- Deprecated node versions show warnings and still run.
- Retired versions cannot be added to new workflows.
- At least one trigger family (an IMAP poll or a GitHub webhook) is proven end to end, with effectively-once processing.

**AI** (all Milestone G; detail in [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md))

**AI-1:** Providers.
- One local provider and two cloud provider adapters pass a shared conformance suite against recorded fixtures: chat, tool calling, structured output and errors.
- Routing never selects a provider below the data class's permitted trust level (tested).

**AI-2:** No data leakage.
- Canary strings in `confidential` and `secret` fields never reach the mock provider when policy denies sending, never survive redaction when sending is allowed, and never appear in traces stored as `hashes-only`.
- Coverage: chat, agent, RAG ingestion and MCP tool arguments.

**AI-3:** Permission enforcement.
- At least **10 denial scenarios** are tested. Each must be denied and recorded:
  - a tool not on the allow-list;
  - an origin not granted;
  - a credential not granted;
  - an `ask` policy left unanswered;
  - an MCP tool not imported;
  - an `ai.send` grant missing;
  - an `ai.send` grant made stale by a prompt change;
  - local-only mode;
  - the agent's depth limit;
  - an unapproved provider.

**AI-4:** Budgets.
- Each of `max_steps`, `max_tokens`, `max_cost` and `timeout` stops an agent at its limit, with a recorded reason.
- Workflow spend caps hold across runs.

**AI-5:** Agent crash recovery.
- A kill test during an agent loop resumes after the last completed tool call and never repeats a non-idempotent tool without review.
- At least 50 iterations with recorded seeds.

**AI-6:** MCP.
- The MCP client runs stdio servers through the process runner. New or changed tool schemas need re-approval (tested).
- The MCP server exposes only selected workflows. Each call is recorded as a run.

**AI-7:** Evaluation regression gate.
- `n3n ai eval` fails CI when a metric drops beyond the configured threshold against a baseline (tested with a deliberately regressed fixture).

### 2.4 Server and enterprise maturity (Tier 2)

**SV-1** (N1): Server API.
- The headless server API matches the CLI's capabilities.
- Every endpoint has an authentication test and an authorization test.
- TLS is required when the server is not bound to loopback.

**SV-2** (N1): Server image.
- A container image passes the engine test suite and a server smoke test.
- A documented upgrade path keeps data intact across one minor version.

**SV-3** (J2): Identity.
- Users, workspaces and RBAC are enforced, with a test per role and permission pair.
- OIDC SSO works against a test identity provider in CI.

**SV-4** (J2): Organisation policy.
- Organisation policies block disallowed node types, egress destinations and AI providers (tested).
- External secret managers and encryption at rest pass their tests.

**SV-5** (M): Multi-user lifecycle.
- Environments with promotion, and Git sync, work.
- Promotion writes audit events.
- Conflicting edits are detected, not silently overwritten.

### 2.5 Distributed execution (Tier 3, optional; requires owner approval, ADR-011)

**DX-1** (N2): The PostgreSQL `Store` passes the same engine test suite as SQLite.

**DX-2** (N2): Remote workers.
- Remote workers use the H1 claim and lease protocol over the network.
- A kill test with at least 3 workers and 200 runs shows 0 duplicate claims, and every orphaned run is taken over within L + heartbeat.

### 2.6 Mapping from the previous 30 criteria

| Former | New | Change |
|---|---|---|
| 1 | LF-1 | Made measurable (success and failure tests per family) |
| 2 | LF-2 | Threshold tightened to < 1.5 s; limit-2 band added; resource budgets added |
| 3 | LF-3 | Defined as bytes per checkpoint within ±20 % and a p95 ratio |
| 4 | LF-4 | 100 → 200 iterations per OS; seeds, integrity check and side-effect counter |
| 5 | LF-5 | Property-test count specified |
| 6 | LF-6 | DST test; all three operating systems |
| 7 | LF-7 | At-least-once and effectively-once terminology |
| 8 | LF-8 | Load size specified |
| 9 | LF-9 | Competing-executor test specified |
| 10 | DE-1 | none |
| 11 | DE-4, DE-5 | Split into the WASM suite and the per-OS process matrix |
| 12 | DE-3 | Trust store and revocation added |
| 13 | INT-1 | Integration family defined |
| 14 | INT-4 | Refresh under concurrency |
| 15 | AI-1 to AI-7 | Expanded from five to seven criteria; data protection added |
| 16 | LF-10 | none |
| 17 | LF-12 | Renamed to capability-bound; "never wider" property added |
| 18 | LF-14 | none |
| 19 | LF-11 | `cargo-deny` and SBOM added |
| 20 | SV-1, SV-3, SV-4 | Split by milestone |
| 21 | LF-13 | Coverage of every sink |
| 22 | LF-17 | Delay specified |
| 23 | LF-15 | Migration rollback and version gate added |
| 24 | LF-17 | none |
| 25 | LF-16 | Close guard, focus trap and live refresh added |
| 26 | LF-20 | Accessibility made measurable (axe screen list, keyboard script, screen-reader protocol) |
| 27 | LF-19 | none |
| 28 | LF-18 | Portable export and import added |
| 29 | LF-21 | none |
| 30 | DX-1, DX-2 | Moved to an optional tier |
| none | DE-2, DE-6, DE-7, DE-8, INT-2, INT-3, INT-5, SV-2, SV-5 | New, from the reconciliation requirements |

## 3. Current standing against the criteria

Living status, updated at the end of each milestone. Allowed values: *Not started*, *In progress*, *Implemented, not fully verified*, *Partially verified*, *Verified*, *Blocked*. A criterion is *Verified* only when every bullet is demonstrated under the rules in §2.0.

Last update: 2026-12-19, end of Milestone D (branch `feature/d-expressions`, stacked on `feature/c-registry`, PR #12). Earlier: end of Milestone C. Hosted CI last ran at `f6fee6a` (4 targets + cargo-audit, green), which included the registry, trust and portable engine tests. Runs from `12971ad` on were refused by GitHub for account billing, so the desktop IPC work and the final C changes are verified locally only (evidence/milestone-c-validation.txt) and are not counted as verified.

| Criterion | Status | Evidence and what remains |
|---|---|---|
| LF-1 | Implemented, not fully verified | D (`feature/d-expressions`, depends on PR #12). Every family has engine success and failure tests (`tests/control_flow.rs`, `tests/waits.rs`):<br>- IF with operators and groups;<br>- switch;<br>- bounded loops (with recovery mid-loop across an engine restart);<br>- merge in all four modes;<br>- error ports;<br>- version-pinned sub-workflows;<br>- `flow.wait` with persisted state.<br><br>Every family has a desktop smoke check: the 38-check smoke covers the IF, switch, loop, merge, error-port and sub-workflow run, plus the wait resumed from the inspector. All of this is local only; hosted CI is blocked by GitHub billing. |
| LF-2 | Not started | H1. |
| LF-3 | Not started | H1. |
| LF-4 | Partially verified | Completed nodes are checkpointed and resume is reviewed (engine recovery tests in CI). No randomized kill test yet (H1). |
| LF-5 | Implemented, not fully verified | D:<br>- the language has no I/O functions; unknown functions are refused at save;<br>- step and time limits stop with an error;<br>- strict mode makes missing paths errors;<br>- three proptest properties of 10,000 generated cases each find no panic or limit escape (`tests/expressions.rs`).<br><br>Local only; the 10,000-case run still has to run in hosted CI, which GitHub billing blocks. |
| LF-6 | Not started | E. Interval scheduling exists only through `n3n up`. |
| LF-7 | Not started | E. |
| LF-8 | Not started | E. |
| LF-9 | Not started | H1. |
| LF-10 | Implemented, not fully verified | C: `engine_call` is removed and every webview operation is its own command; granting, deleting and plugin removal (and unsigned plugin install) need Rust-owned native confirmation. The desktop smoke injects calls from the webview script context: the removed bridge and the old grant/delete commands are unreachable, and sensitive commands with no confirmation answer change nothing (33/33 locally). Remaining: the smoke run in hosted CI on all three OSes, blocked by GitHub billing. |
| LF-11 | Partially verified | `npm audit` and `cargo audit` report 0 vulnerabilities; three unmaintained warnings (zbus_names, zvariant, zvariant_derive via keyring) have a dated rationale (review 2027-03-19). C added `cargo deny` (sources, licences) and per-build CycloneDX SBOM artifacts, verified locally including negative cases (docs/development/supply-chain.md); not yet run in hosted CI (billing). Remaining: CI runs; SBOM published with each release (S). |
| LF-12 | Verified | All bullets are covered by tests that ran in hosted CI (B.1 run 50459986526; `f6fee6a` on this branch): fingerprints over registry-declared capabilities with byte-identical golden values (`tests/registry.rs`); layout, label and description edits keep grants; path, origin, method, credential alias and capability-set changes invalidate or narrow them; never-wider migration property test; several grants per workflow (`tests/grants.rs`). Method grants are bound to the exact method, which is stricter than a method class: any class change invalidates. |
| LF-13 | Not started | H1, K. |
| LF-14 | Partially verified | Append-only `audit_events` with triggers; tests in CI prove grant, plugin and deletion events write records and that records cannot be updated or deleted; credential events are covered by the opt-in keystore test (run locally, not in CI). Remaining: keystore test in CI (J1), export (K). |
| LF-15 | Partially verified | Older binaries refuse newer schemas, and a failed migration rolls back completely with an automatic `VACUUM INTO` backup taken first (tests in CI). Remaining (H1): paged history, retention sweep, `n3n backup`/`restore` round trip. |
| LF-16 | Partially verified | The desktop smoke suite (29 checks) runs in CI on Linux, Windows and macOS for every push; it proves the close guard prompts with unsaved edits, the focus trap and live refresh by polling. Remaining (H1): live refresh from service events, close-guard coverage of active runs in the smoke suite. |
| LF-17 | Not started | K. |
| LF-18 | Partially verified | Format part (C), tested in hosted CI at `f6fee6a` (`tests/portable.rs`): export/import round-trips with credential aliases; the export contains no secrets, grants, folder paths or history; missing aliases are reported on import. Remaining (M): version list, diff and rollback with an audit event. |
| LF-19 | Not started | L. |
| LF-20 | Not started | O. |
| LF-21 | Not started | S. Checksums and provenance files exist; nothing is signed. |
| DE-1 | Implemented, not fully verified | All built-in types (13 in C, 20 after D) are served by the registry with a JSON Schema, a hand-written or schema-generated form, and generated documentation (`n3n nodes docs`, committed as docs/workflow-engine/node-reference.md with a freshness test). `tests/golden_outputs.rs` reproduces outputs recorded with the pre-registry engine (main `0560abd`). Remaining: the golden and docs tests and the schema-form smoke check in hosted CI (billing). |
| DE-2 | Partially verified | Types are versioned `type@version` and pinned in run records (tested in hosted CI at `f6fee6a`); the expression-language version is pinned too and a newer version or unknown pinned type is refused before any state change (local only). Remaining: CI run; re-running historical snapshots after an engine upgrade on the deterministic fixture set (H1). |
| DE-3 | Implemented, not fully verified | Signed packages (ed25519); the engine refuses tampered packages, untrusted or revoked keys and revoked plugins, at install and again before run, approve and resume (`tests/trust.rs`, hosted CI at `f6fee6a`). The trust store is listed and edited with `n3n trust`. Unsigned manifests install only with explicit development-mode consent (`--allow-unsigned`, native desktop confirmation), tested locally. Remaining: hosted CI for the consent tests (billing). |
| DE-4 | Not started | I. |
| DE-5 | Not started | I. |
| DE-6 | Not started | I. |
| DE-7 | Not started | O. |
| DE-8 | Not started | O. SDK licensing is an open owner decision (ADR-022). |
| INT-1 | Not started | F. |
| INT-2 | Not started | F. |
| INT-3 | Not started | F. |
| INT-4 | Not started | J1. |
| INT-5 | Not started | F. |
| AI-1 | Not started | G. |
| AI-2 | Not started | G. |
| AI-3 | Not started | G. |
| AI-4 | Not started | G. |
| AI-5 | Not started | G. |
| AI-6 | Not started | G. |
| AI-7 | Not started | G. |
| SV-1 | Not started | N1. |
| SV-2 | Not started | N1. |
| SV-3 | Not started | J2. |
| SV-4 | Not started | J2. |
| SV-5 | Not started | M. |
| DX-1 | Not started | N2 (optional). |
| DX-2 | Not started | N2 (optional). |

**Summary:** 1 of 48 verified (LF-12); 7 partially verified (LF-4, LF-11, LF-14, LF-15, LF-16, LF-18, DE-2); 5 implemented, not fully verified (LF-1, LF-5, LF-10, DE-1, DE-3) pending hosted CI, which GitHub billing currently blocks; 35 not started; none blocked by design. Tier 1 (local-first production) needs all 21 LF criteria. Tier 2 and Tier 3 are not prerequisites for Tier 1.
