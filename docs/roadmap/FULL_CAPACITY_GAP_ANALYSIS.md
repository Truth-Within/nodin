# nodin: full-capacity gap analysis

**Status:** Planning document from the research audit, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed. Nothing in it is implemented unless it is marked as implemented. Structural recommendations are entries in [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md).
**Audit date:** 2026-12-19
**Audited code:**
- `main` at `a43df1d` (Milestone A).
- `feature/editor-completeness` at `4e95970` (PR #9, Milestone B, open and not merged).

**Companion documents**
- [MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md): milestones and next steps.
- [TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md): current and target architecture.
- [INTEGRATION_ECOSYSTEM_ROADMAP.md](INTEGRATION_ECOSYSTEM_ROADMAP.md)
- [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md)
- [SECURITY_AND_RELIABILITY_ROADMAP.md](SECURITY_AND_RELIABILITY_ROADMAP.md): risk register.
- [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md): maturity ratings and full-capacity criteria.
- [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md): decisions, approved by the owner on 2026-12-19 except ADR-022.

## 0. Verified repository state

| Item | Verified value | How it was checked |
|---|---|---|
| `main` | `a43df1d54479a9971fd9f8a7002c7c94983eaea4`, the merge commit of PR #8 (merged 2026-12-19T04:26:17Z; parents `500c887` and `5442823`, the PR #8 head). | `git rev-parse origin/main`; `git cat-file -p`; `GET /pulls/8` (`merge_commit_sha`) |
| Reported commit `e434f14e94913e0911f0d978a70d2e7c9d983eaea` | **Not a valid commit id.** It has 41 hexadecimal characters (a SHA-1 has 40). It is in no local or remote ref, and `GET /commits/e434f14…` returns 422 "No commit found". It shares only fragments (`8a70`, `7c9`, `983eaea`) with the real merge commit. This is consistent with a transcription error, but its origin cannot be proven. All documents use `a43df1d`. See risk P-1 in [SECURITY_AND_RELIABILITY_ROADMAP.md](SECURITY_AND_RELIABILITY_ROADMAP.md#process-risks). | `git cat-file -t`, `git branch -a --contains`, GitHub API |
| Remote and working tree | `origin` is `https://github.com/Truth-Within/nodin`. The checked-out branch is `feature/editor-completeness`. The only untracked files are the eight `docs/roadmap/*.md` planning documents; no tracked file is modified. | `git remote -v`, `git status` |
| PR #9 | Open and not merged. Head `4e959701643cc04de730a81525840e27df643568`, base `a43df1d`, mergeable state `clean`, 0 reviews, 0 comments. The merge base equals `main`: the branch is 7 commits ahead and 0 behind. | `GET /pulls/9`; `git merge-base`; `git rev-list --left-right --count` |
| PR #9 CI | Native validation run 50448266901 succeeded on Ubuntu x64, Windows x64, macOS Intel and macOS Apple Silicon. Both cargo-audit runs (push 50448266912, pull request 50448935888) succeeded. | GitHub Actions API |
| Other PRs | #1–#5 merged. #6 closed (GitHub also lists it as merged because #8 contained it). #7 closed. #8 merged. | GitHub API |
| Branches | `main`, `feature/editor-completeness`, eight earlier `feature/*` branches and `claude/modest-ptolemy-d7o88o`. All still exist. | `git branch -a` |
| Source size | Rust engine, CLI and Tauri backend: about 1,890 lines. React UI: 15 components plus `graph.ts`, `runs.ts` and `api.ts`. | `wc -l` |
| Tests run during the audit | 40 Rust tests pass and 2 opt-in keystore tests are skipped by default; when run explicitly they pass. 11 frontend unit tests pass. The native desktop smoke suite passes 22 of 22 checks, but it runs only locally on Linux and is not part of CI. | Local runs on Ubuntu 24.04; PR #9 evidence file |

Throughout this document, "Milestone B" means the code on PR #9. Because PR #9 is not merged, `main` still has the pre-Milestone-B editor.

## 1. Executive technical assessment

**What nodin is today.** nodin is a working local, single-user prototype of a workflow engine. It has a small Rust core shared by a CLI (`n3n`) and a Tauri desktop editor, and it stores everything in SQLite.
- It runs directed acyclic workflows built from **13 built-in node types** plus data-only declarative plugins.
- Every node runs one after another. The engine saves the run state after each step, and a run can be approved, cancelled or resumed after review.
- File, HTTP and credential access each need an explicit grant, and each grant is tied to the exact saved definition.

**What it does well**
1. **Safety thinking that is unusual at this stage.**
   - Filesystem access goes through capability-based directory handles (cap-std), tested against symlink escapes and `..` traversal.
   - HTTP access is restricted by origin and method, refuses redirects, ignores proxies and caps request and response size.
   - Credentials live only in the OS keyring, never in the database, and a credential is redacted from HTTP responses before storage.
   - Plugins are data only; no third-party code runs.
   - Resume is explicit and requires acknowledging that external side effects may have already happened.
2. **Honest engineering records.** Claims are backed by tests, and CI runs on four platforms with dependency auditing.
3. **One engine for both clients.** The CLI and desktop call the same library on the same database, so they never disagree about rules.
4. **Durable run records.** Each run stores a snapshot of the definition it executed, so approval and resume use what actually ran, not what was edited later.

**Most significant weaknesses**
1. **Execution model.** Runs are strictly sequential and in-process. There is no parallelism, loops, sub-workflows, error branches or job queue. The comparison in `logic.if` is plain equality only. Expressions work only when the whole string is a single `{{path}}` reference.
2. **Storage model.** Every checkpoint rewrites the whole run record, including the definition snapshot and all outputs (each output can be up to 4 MiB). Write cost therefore grows roughly with the square of the number of nodes. All database access goes through one mutex-guarded connection, and it runs synchronously on async worker threads.
3. **Grant model.**
   - Each workflow can hold only **one** folder grant and **one** HTTP origin grant; the tables are keyed by workflow id, so a new grant replaces the old one.
   - Grants compare the serialized definition exactly, so **moving a node on the canvas and saving invalidates all of the workflow's grants**. This was confirmed at runtime during the audit.
4. **Desktop IPC.** A single `engine_call` command lets any script in the webview call every engine method, including delete, grants and credential writes.
5. **Extensibility.** The node set is hard-coded: a `TYPES` array, a `match` in `execute`, and per-kind branches in `execute_run`. There is no registry, no node metadata or schemas, and no way to run third-party code safely.
6. **Triggers.**
   - Only manual runs and a fixed-interval schedule exist.
   - The scheduler runs only while `n3n up` (or `n3n serve`) is running. The desktop app neither runs the scheduler nor offers scheduling.
   - There are no webhooks, cron expressions or event triggers.
7. **Integrations and AI.** One generic HTTP node (JSON bodies, bearer authentication only, no custom headers) and four file operations. No OAuth, no service integrations, no AI.

**Maturity.** nodin is an *advanced prototype* for one technical user on one machine. It is not ready for production workloads, teams or third-party developers.

**Distance from the full vision.** The foundations are good, and the persistence, safety and recovery ideas are worth keeping. The gap is still large:
- most of the capabilities in audits C–O are not implemented;
- several current foundations need incremental redesign before they can carry that load: the storage model, the grant binding, the node dispatch and the IPC surface.

None of this calls for a rewrite. See [TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md).

## 2. Master capability matrix

**Status vocabulary**
- **IV:** implemented and verified.
- **II:** implemented, insufficiently verified.
- **PI:** partially implemented.
- **PP:** prototype or placeholder.
- **NI:** not implemented.
- **UV:** unknown or unverified.

**Priority:** P0 (needed before the next feature milestone), P1, P2, P3.

**Source path shorthand**
- `core/` = `crates/nodin-core/src/`
- `ct/` = `crates/nodin-core/tests/`
- `cli` = `crates/n3n/src/main.rs`
- `clit` = `crates/n3n/tests/cli.rs`
- `tauri` = `apps/nodin/src-tauri/src/lib.rs`
- `ui/` = `apps/nodin/src/`

### Audit A: core engine and workflow architecture

| Capability | Current implementation | Status | Evidence | Missing work | Dependencies | Priority |
|---|---|---|---|---|---|---|
| Workflow representation | Schema 1. A workflow has nodes, connections, variables and settings; unknown fields are kept through flattened `extra`. | IV | `core/lib.rs` `Workflow` and `Node`; `ct/engine.rs::preserves_workflow_and_node_metadata` | Schema versioning and migration plan; per-node type versions | Registry (C) | P1 |
| Serialization | serde_json. Import is capped at 4 MiB by the CLI. | IV | `cli` import; `ct/engine.rs` | Canonical serialization that does not depend on layout fields (see grants) | none | P0 |
| Validation | Checks the schema version, id, size limits (500 nodes, 2,000 connections), duplicate ids, known types, the retry range, port rules and cycles. | IV | `core/lib.rs::validate`; `ct/engine.rs::rejects_cycle_unknown_node_and_invalid_ports` | Per-node parameter schema validation; structured error list with node and field paths | Registry (C) | P1 |
| Execution graph | Sorts nodes into dependency order, which costs O(n²·e) in the worst case. Runs them sequentially. | IV | `validate`, `execute_run` | Ready-queue scheduler for parallel branches; cycles for loops | D, H | P1 |
| Node dispatch | A hard-coded string `match` plus `starts_with("file.")` and `http.request` branches. | PI | `core/lib.rs::execute` and `execute_run` | A uniform `NodeHandler` interface through a registry | C | P0 |
| Execution context | Each node sees `{input, nodes.<id>, variables}`, plus `item` inside `data.map`. | IV | `execute_run` builds `env`; `ct/engine.rs::persisted_order_and_expressions` | Run metadata (run id, attempt, trigger), secrets via handles, environment variables | D | P1 |
| Data passing | A node with one live input receives that value; with several it receives an array (an implicit merge). | II | `execute_run` | Explicit merge modes; item lists versus single values; typed ports | D | P1 |
| Versioning | Every save adds a row to `versions`. | PI | `core/lib.rs::save` | **No read API**: no list, diff or rollback in the engine, CLI or UI (the historical CLI docs mention `workflow versions`, which does not exist in the Rust CLI) | M | P2 |
| Persistence | SQLite in WAL mode with simple numbered migrations (1–6). | IV | `Engine::open` | Real migration runner with down-paths and schema checks; normalized run and node tables | H1 | P1 |
| Execution state | One JSON document per run, saved before and after each attempt. | IV | `checkpoint`; `ct/recovery.rs` | Avoid rewriting the whole record each time (cost grows with the square of node count) | H1 | P0 |
| Cancellation | Cancellation is recorded in the database. The run checks for it every 50 ms and races it against the work in `tokio::select!`. Cancellation is cooperative. | IV | `cancel`, `wait_for_cancellation`; `ct/cancellation.rs`; `clit::native_cli_cancels_waiting_execution` | Cancellation tokens passed into handlers; per-node cleanup hooks | C | P2 |
| Resume and recovery | Explicit acknowledgement, a per-run OS file lock, at most 20 recoveries, completed nodes kept. | IV | `core/recovery.rs`; `ct/recovery.rs`; `clit::killed_cli_recovers…` | Automatic recovery policy for idempotent nodes; a lease and heartbeat for multi-process use | H1 | P2 |
| Error propagation | The first failure after retries fails the whole run. Retries apply to **every** error, including permission and validation errors that cannot succeed on retry. | PI | `execute_run` | Error branches and try/catch; classifying errors as retryable or not | D | P1 |
| Transaction safety | Saves, cancellation, approval claims, deletion and credential replacement use transactions. Checkpoints are single statements. | IV | `save`, `cancel`, `approve`, `workflows.rs`; `ct/workflows.rs` | Transaction around the final status together with the outputs (already the case in `finish_run`) | none | none |
| Concurrency | Several runs can proceed in one process through Tokio, sharing a `Mutex<Connection>`. SQLite calls block async threads. Approval claims are atomic between clients. | PI | `Engine { db: Arc<Mutex<Connection>> }`; `ct/engine.rs::approval_claim_is_atomic_between_clients` | Connection pool or a dedicated database thread; limits on concurrent runs | H1 | P1 |
| Resource management | Fixed limits: 4 MiB per node output, 10,000 map items, 1 MiB file and HTTP payloads, workflow timeout up to 86,400 s. | II | `execute`, `http.rs`, `filesystem.rs` | Total memory and payload budget per run; history retention; output offloading | H1, I | P1 |
| Large or complex workflows | Bounded at 500 nodes, sequential execution, whole-record rewrites. | PI | as above | See H1 | H1 | P1 |

### Audit B: node registry and plugin ecosystem

| Capability | Current implementation | Status | Evidence | Missing work | Dependencies | Priority |
|---|---|---|---|---|---|---|
| Node definitions | A static `TYPES` list of 13 names. | PI | `core/lib.rs` | Descriptor per node: id, version, metadata, schemas, capabilities, handler | none | P0 |
| Metadata and schemas | None in the engine. The desktop's typed forms are hand-written for each type in `ui/components/NodeForm.tsx`. | NI | none | JSON Schema for parameters and outputs; forms generated from it | C | P0 |
| Node versioning | None. A plugin has a free-text `version` but no compatibility checks. | NI | `core/plugins.rs` | Semantic versions per node and migration hooks | C | P1 |
| Declarative plugins | Manifest schema 1. The base must be `data.identity`, `data.set` or `data.map`; parameters are defaults; permissions must be empty; 256 KiB maximum. The plugin is expanded into the definition and the snapshot. | IV | `core/plugins.rs`; `ct/plugins.rs`; `clit::native_plugin_cli_lifecycle`; desktop smoke | Richer declarative bases (HTTP templates); signatures | C, J | P1 |
| Dynamic discovery | `integrations()` lists built-in types plus installed plugins. | II | `core/plugins.rs::integrations` | Categories, search metadata, documentation links | C | P1 |
| Plugin isolation | Not needed today because no code runs. | IV (by design) | `Plugin::validate` refuses permissions | Isolated runtime for code plugins | G, C | P1 |
| Third-party code plugins | None. | NI | none | See [TARGET_ARCHITECTURE.md §4](TARGET_ARCHITECTURE.md#4-unified-node-registry-and-plugin-runtime) | C, G, J | P1 |
| Documentation generation | None. | NI | none | Generate it from node descriptors | C | P3 |

### Audit C: workflow intelligence and control flow

| Capability | Current implementation | Status | Evidence | Missing work | Dependencies | Priority |
|---|---|---|---|---|---|---|
| IF/ELSE | `logic.if` compares `left == equals` (JSON equality). True and false ports exist; the branch not taken is skipped. Milestone B shows labelled ports in the editor. | IV (equality only) | `execute`; `ct/engine.rs::branching_skips_failure`; smoke checks 16 and 17 (PR #9) | Operators (`<`, contains, regex, empty, type), AND/OR groups | D | P1 |
| Switch/case | none | NI | none | N-way ports | D (engine) | P1 |
| Nested conditions | Only by chaining `logic.if` nodes | PI | none | Condition groups | D | P2 |
| Loops and iteration | `data.map` applies a template to each item. Cycles are rejected. | PI | `execute` `data.map` | Loop-over-items scope; `while`/`until` with bounds; break/continue | D (engine) | P1 |
| Parallel execution | none (sequential) | NI | `execute_run` | Ready-queue scheduler with a concurrency limit | H1 (engine) | P1 |
| Merge and synchronisation | Implicit: several live inputs become an array; the node waits for all parents to finish | PI | `execute_run` | Merge modes: wait-all, first, append, by key | D | P1 |
| Wait/resume | `flow.delay` (up to 1 day, run held in memory); `flow.approval` (persisted, resumable) | PI | `ct/engine.rs::timeout_and_approval` | Wait semantics and persisted waiting state (D); durable wakeup and scheduling infrastructure (H1); trigger sources and event delivery into waits (E). See ADR-010. | D, H1, E | P1 |
| Sub-workflows | none | NI | none | Execute-workflow node with a pinned version; recursion limits | D, M | P1 |
| Error branches and try/catch/finally | none; a failure stops the run | NI | none | Error output port; per-workflow error handler | D (engine) | P1 |
| Workflow variables | `variables` is passed into the context, read-only | PI | `execute_run` env | Set-variable node; scoped variables | D | P2 |
| Expressions | Only a whole string `{{a.b.0}}` is resolved, by path lookup. A missing path yields `null` silently. There is no interpolation inside strings, no operators and no functions. | PI | `core/lib.rs::resolve` | A sandboxed expression language (see [TARGET_ARCHITECTURE.md §5](TARGET_ARCHITECTURE.md#5-expression-and-control-flow-model)); strict-mode errors | D | P0 for D |
| Workflow composition and reusable components | Plugins provide parameter presets only | PP | `core/plugins.rs` | Sub-workflows; templates | D, M | P2 |

Engine work versus frontend work: switch, loops, parallelism, merge modes, error branches, sub-workflows, durable waits and expressions all need **engine** changes, because the engine owns the rules. Condition builders, loop scopes and port labels are frontend work built on top of them.

### Audit D: triggers and events

| Capability | Current implementation | Status | Evidence | Missing work | Dependencies | Priority |
|---|---|---|---|---|---|---|
| Manual execution | CLI `workflow run`; desktop Run | IV | `clit::native_cli_persists_and_runs`; smoke | none | none | none |
| Interval schedule | `schedules(interval, next)`, polled every 100 ms by `serve`. Runs are executed **sequentially**. A missed interval runs once and does not catch up. The scheduler needs `n3n up`; the desktop does not run it or offer scheduling. | II | `Engine::serve`; `ct/engine.rs::background_schedule_and_single_instance`; `clit::detached_native_service_schedules_and_stops` | Desktop scheduling UI; overlap policy; service status in the desktop | E | P1 |
| Cron | none | NI | none | Cron parser with time zones and DST rules | E | P1 |
| Webhooks | none (no HTTP listener anywhere) | NI | none | Local listener with an auth token; optional tunnel or relay | E, J | P1 |
| Polling triggers | none | NI | none | A poll handler with a cursor and deduplication | E, C | P1 |
| Filesystem, database, queue, email, desktop and startup events | none | NI | none | Event sources as registry plugins | E, C, L | P2 |
| Event persistence, deduplication and retry | none | NI | none | Event inbox table, idempotency keys, dead-letter queue | E, H1 | P1 |

### Audit E: integration ecosystem

| Capability | Current implementation | Status | Evidence | Missing work | Dependencies | Priority |
|---|---|---|---|---|---|---|
| REST (generic HTTP) | `http.request`. Accepts only the parameters `url`, `method`, `json`, `timeout` and `credential`. Custom headers, query builders, form or multipart bodies and binary responses are refused. Redirects are refused. Bodies are capped at 1 MiB. Response bodies must be UTF-8. | IV (narrow) | `core/http.rs`; `ct/http.rs` (3 tests); desktop smoke | Headers (with an allow-list), query parameters, form and multipart bodies, binary data, pagination helpers, optional redirect policy | C, I | P1 |
| Authentication | Bearer tokens only, from the OS keyring, HTTPS required (numeric loopback exempt) | IV | `core/credentials.rs`; `ct/credentials.rs` | API key in a header or query string, Basic, OAuth 2.0 (authorization code with PKCE, client credentials, refresh) | J1 | P1 |
| GraphQL | possible only by POSTing JSON through `http.request` | PI | none | GraphQL node with variables and pagination | F | P2 |
| Service integrations (databases, cloud, messaging and so on) | none | NI | none | See [INTEGRATION_ECOSYSTEM_ROADMAP.md](INTEGRATION_ECOSYSTEM_ROADMAP.md) | C, J1, I | P1–P3 |
| File integration | `file.read`, `file.create` (never overwrites), `file.list`, `file.mkdir`. UTF-8 text only, 1 MiB, 1,000 directory entries. **One folder grant per workflow.** | IV | `core/filesystem.rs`; `ct/filesystem.rs` (4 tests) | Binary data, write modes, move and delete with confirmation policy, multiple grants | I, J | P1 |
| n8n import | Not in the Rust CLI (it existed only in the archived prototype) | NI | `cli` command list | Optional converter, best effort | O | P3 |

### Audit F: AI and agents

All capabilities in this audit are **NI**: multiple model providers, local inference or Ollama, OpenAI-compatible APIs, routing, AI and agent nodes, tool calling, memory, RAG, vector stores, ingestion, structured outputs, multi-agent workflows, agent permissions, evaluation, tracing, token and cost tracking, and MCP client or server.

Two existing pieces are reusable foundations:
- `flow.approval`, which is a human-approval primitive;
- grants (today with exact-definition binding; capability-bound grants are approved in ADR-005), which are a permission primitive.

Design: [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md). Hard dependencies: C (registry), D (expressions and loops), I (data and sandbox), F (HTTP v2, egress controls), J1 (credentials and OAuth) and the H1 tracing foundation (ADR-009). Soft dependency: K (dashboards and OpenTelemetry export). Priority P1 after C and D.

### Audit G: code execution and developer extensibility

| Capability | Status | Evidence and notes | Priority |
|---|---|---|---|
| JavaScript/TypeScript, Python and shell execution | NI | The README says process execution is not implemented, and the code agrees | P1 (sandboxed only) |
| Custom scripts and reusable functions | NI | none | P2 |
| Expression evaluation | PI | Path lookup only (`resolve`) | P0 for D |
| Package dependencies, sandboxing, CPU and memory limits, worker isolation | NI | No process or WASM runtime | P1 |
| Execution timeouts | PI | Workflow-level and per-HTTP-request timeouts exist; there is no per-node timeout | P1 |

Recommendation: WebAssembly (WASI) components as the default sandbox, plus an optional, separately granted OS-process runner for Python and shell that is never inside the core process. See [TARGET_ARCHITECTURE.md §6](TARGET_ARCHITECTURE.md#6-code-execution-sandbox).

### Audit H: execution runtime and distribution

| Capability | Current implementation | Status | Evidence | Missing work | Priority |
|---|---|---|---|---|---|
| Persistent execution and checkpointing | Saves before and after each attempt | IV | `ct/recovery.rs`; `clit::killed_cli_recovers…` | Incremental saves (see A) | P0 |
| Idempotency and retry safety | Completed nodes are never re-run on resume. `file.create` refuses to overwrite. There are no idempotency keys. | PI | `ct/recovery.rs` | Idempotency keys for HTTP and integration calls; per-node retry classification | P1 |
| Parallel workflows | Possible in one process; the scheduler runs sequentially | PI | `serve` | Worker pool with concurrency limits | P1 |
| Job queue, priorities, backpressure, dead-letter queue | none | NI | none | Persistent queue table plus workers ([TARGET_ARCHITECTURE.md §3](TARGET_ARCHITECTURE.md#3-runtime-evolution)) | P1 |
| Graceful shutdown | The service stops after the current execution; Ctrl-C ends the loop. Closing the desktop window kills in-process runs, which then need manual recovery. | PI | `stop_service`; `clit::detached…` | Hand runs off to the background service; drain mode | P1 |
| Restart recovery | Manual and reviewed only | PI | `core/recovery.rs` | Automatic policy for nodes marked idempotent | P2 |
| Distributed or horizontal scaling | none (SQLite, local file locks) | NI | `recovery.rs` notes | Tier 3, optional (ADR-011): a PostgreSQL backend and remote workers (N2) | P3 |

**Suitability:** local, single user, a modest number of workflows. Not suitable for distributed production workloads.

**Tiers (ADR-011, approved 2026-12-19).** Tier 1 is local-first production (desktop, CLI and local service); Tier 2 a supported headless server (N1); Tier 3 distributed execution (N2). Tier 1 maturity does not require Tier 2 or Tier 3, and Kubernetes or distributed execution is not a prerequisite for local-first maturity without the owner's approval.

### Audit I: data management

| Capability | Status | Evidence and notes | Priority |
|---|---|---|---|
| JSON processing | PI | `data.set`, `data.map` and path lookup; no filter, sort, group or JSONPath | P1 |
| CSV, Excel, XML | NI | none | P2 |
| JSONPath and JMESPath | NI | none | P1 (with the expression language) |
| Database operations | NI | none | P2 |
| Pagination and batch processing | NI | `data.map` caps at 10,000 items; there are no batch nodes | P1 |
| File streaming and large payloads | NI | Everything is in memory; 1–4 MiB caps; outputs are stored inline in run JSON | P1 |
| Binary data | NI | UTF-8 only | P1 |
| Data retention | NI | Runs are kept forever. `runs()` returns only the newest 100, and older runs cannot be listed by any client | P1 |
| Encryption at rest (database) | NI | SQLite is plaintext. Secrets are in the OS keyring; outputs and inputs are not encrypted | P2 |
| Execution output storage | PI | Inline JSON with a 4 MiB cap per node | P1 |

### Audit J: credentials, identity and security

Summary only; the full register is in [SECURITY_AND_RELIABILITY_ROADMAP.md](SECURITY_AND_RELIABILITY_ROADMAP.md).

| Capability | Current implementation | Status | Evidence | Priority |
|---|---|---|---|---|
| Credential storage | OS keyring (keyring 3.6.3: Secret Service, Keychain, Credential Manager). The database holds only the id and an opaque store key. A replacement writes a fresh keyring entry and then commits the database change. | IV (Linux); II (Windows and macOS: CI builds them but keystore tests run only when opted in, locally) | `core/credentials.rs`; `ct/credentials.rs`; evidence `native-keystore-tests.txt` | P1 |
| Secret handling | `Zeroizing<String>`; bearer token only; visible ASCII, at most 4 KiB; redacted from stored HTTP text | IV | `ct/credentials.rs::native_store_authenticated_http_and_redaction` | none |
| OAuth and token refresh | none | NI | none | P1 (before F) |
| Permission enforcement | Folder, HTTP and credential grants with exact-definition binding (tied to the exact serialized definition) | IV, with design flaws | `ct/filesystem.rs`, `ct/http.rs`, audit probe | P0 (flaws) |
| IPC least privilege | One `engine_call` with 27 methods, every one reachable from the webview | PI | `tauri` | P0 |
| Audit logging | Approvals and recoveries are recorded inside run records; grant and credential changes are not logged | PI | `approve`, `resume` | P1 |
| Error redaction | HTTP errors omit URLs (`without_url`); keystore errors are generic | II | `http.rs`, `credentials.rs` | P2 |
| Dependency advisories | 0 vulnerabilities; 6 informational warnings | IV | `security-audit.yml`; `docs/development/security-audit.md` | P2 |
| RBAC, organisations, SSO, MFA, rotation, external secret managers, signed plugins, execution policies | none | NI | none | P2–P3 |

### Audit K: monitoring and observability

| Capability | Status | Evidence and notes | Priority |
|---|---|---|---|
| Execution history | IV (newest 100 only) | `runs()`; Milestone B inspector | P1 (paging) |
| Node outputs and errors | IV | Run record; inspector (PR #9) | none |
| Live execution state | PI | Run state is saved after each step, but the desktop does not refresh automatically (PR #9 limit) | P1 |
| Duration | PI | `created` and `finished` per run; no per-node timing | P1 |
| Structured logs | NI | `eprintln!` in the scheduler only; no log files; the historical `n3n logs` command does not exist | P1 |
| Metrics, health, OpenTelemetry | NI | `n3n doctor` reports static facts | P2 |
| Notifications and alerts on failure | NI | none | P1 |
| Audit trails | PI | See J | P1 |
| AI cost tracking | NI | none | with G |
| Log retention and exportable reports | NI | none | P2 |

### Audit L: native desktop and OS automation

| Capability | Status | Evidence and notes |
|---|---|---|
| Tauri desktop app (Linux, Windows, macOS) | II | Builds and packages on all four CI targets. UI interaction is tested only on Linux, locally |
| Linux AT-SPI, X11/Wayland input, systemd units, notifications, terminal | NI | No adapters; Tauri runs with `core:default` only |
| Windows UI Automation, PowerShell, services, Task Scheduler, notifications | NI | none |
| macOS Accessibility, Apple Events, Shortcuts, LaunchAgents, notifications | NI | none |
| Filesystem | IV (scoped grants only) | `filesystem.rs` |
| Processes | NI | none |
| Background service at login | NI | `n3n up --detach` exists; no installer registers it |

OS automation needs new, per-platform adapters, each running under an explicit consent model; see the [roadmap, Milestone L](MASTER_DEVELOPMENT_ROADMAP.md#milestone-l-native-desktop-and-os-automation).

### Audit M: collaboration and workflow lifecycle

| Capability | Status | Evidence and notes |
|---|---|---|
| Import and export | IV | CLI `workflow import` and `export` |
| Version history | PI | Stored but cannot be read (see A) |
| Version comparison and rollback | NI | none |
| Multi-user, workspaces, team permissions, comments, ownership | NI | Single local user by design |
| Environments (development, staging, production) and deployment approval | NI | none |
| Git integration | NI | none (the JSON format is diff-friendly) |
| Reusable components and templates | PP | Plugins provide parameter presets only |

### Audit N: deployment and infrastructure

| Capability | Status | Evidence and notes |
|---|---|---|
| Desktop packaging | II | CI builds Linux DEB, RPM and AppImage; Windows MSI and NSIS EXE; macOS APP and DMG. Locally, only the Ubuntu DEB has been installed and launched |
| Background service | PI | `n3n up --detach`, `engine stop`; no OS service registration |
| Headless mode | PI | The CLI runs headless; there is no API server |
| Server mode, Docker, Kubernetes, remote workers, cloud control plane | NI | No Dockerfile; no network API. Server mode is Tier 2 (N1); remote workers and Kubernetes are Tier 3 and optional (N2, ADR-011) |
| Database migration | PI | Additive `CREATE TABLE IF NOT EXISTS` steps with a version table |
| Backup and restore | NI | The prototype's `n3n backup` is absent from the Rust CLI |
| Automatic updates | NI | No Tauri updater configured |
| Signed binaries and notarization | NI | No signing credentials (recorded as blocked) |
| Release verification | PI | Checksums and `PROVENANCE.json` per artifact (`scripts/collect_release.py`); no attestations |
| Air-gapped operation | PI | Works offline by construction; not tested |

### Audit O: UX, accessibility and ecosystem maturity

| Capability | Status | Evidence and notes |
|---|---|---|
| Visual editor: canvas, pan, zoom, minimap, connect | IV | React Flow; smoke suite |
| Node library and search | IV (substring search over type names) | `ui/components/Sidebar.tsx` |
| Configuration forms | IV for the 13 built-in types (PR #9); Advanced JSON for everything else | `NodeForm.tsx`; smoke check 17 |
| Execution inspector | IV (PR #9) | `ExecutionPanel.tsx`; smoke checks 18 and 19 |
| Undo/redo, copy/paste, multi-select actions, auto-layout | NI | None in the Rust editor. The historical desktop guide describes the prototype |
| Keyboard navigation and focus management | PI | Tabs support arrow keys; dialogs focus Cancel and close on Escape but **do not trap focus**; connecting nodes requires a pointer |
| Responsive layout | II | Breakpoints at 1100 px and 820 px (PR #9); checked visually only |
| Templates, onboarding, contextual help | PP | One example workflow (`examples/rust-hello.json`); hints on forms |
| Marketplace | NI | none |
| Import from other platforms | NI | none |
| Developer documentation | PI | Plugin SDK document and engine documents; many documents are historical and marked as such |

**Reported Milestone B limitations, each checked against the code**

| Reported limitation | Verified? | Evidence |
|---|---|---|
| No unsaved-edit warning when the window closes | Yes | No `onCloseRequested` or `CloseRequested` handler in `ui/` or `tauri` |
| Desktop UI automation only on Linux | Yes, and only locally; the smoke suite is not in CI | `validate.yml` has no smoke step |
| No undo/redo | Yes | No history stack in `App.tsx` |
| Keyboard and accessibility weaknesses | Yes | No focus trap in `ConfirmDialog`; handles need a pointer |
| Backspace deletes without confirmation | Yes | React Flow's default `deleteKeyCode` (`Backspace`) is not overridden in `WorkflowCanvas.tsx` |
| Running workflows do not refresh automatically | Yes | No polling; refresh happens only after actions. In addition, `run` IPC calls wait for the whole run to finish |
| History capped at 100 | Yes | `core/lib.rs::runs` uses `LIMIT 100` |
| Broad IPC exposure | Yes | `tauri::engine_call` |

**Additional finding:** moving a node invalidates the workflow's grants. Confirmed by runtime probe: run → move node → save → run fails with "Filesystem grant is stale".

## 3. Product benchmarking

**Method and caveat.** These comparisons come from vendor documentation and public material known at the time of writing. A few points were spot-checked with web searches on 2026-12-19: n8n AI Agent and MCP support, the licences of Activepieces, Windmill and Node-RED, Temporal's replay model, and Tauri WebDriver platform support. Pricing and fast-moving features should be re-verified before any decision that relies on them.

| Dimension | n8n | Node-RED | Activepieces | Temporal | Windmill | Zapier and Make | Huginn | **nodin today** |
|---|---|---|---|---|---|---|---|---|
| Workflow model | Visual DAG with loops, merge, sub-workflows and error workflows | Flow-based message passing | Linear steps with branches and loops | Code-defined durable workflows with replay | Scripts plus flows | Linear or visual scenarios | Agent event graph | Visual DAG, sequential, IF only |
| Integrations | Very large catalogue plus generic HTTP | Large community node library | Large catalogue of "pieces" (MIT core) | None (it is a code SDK) | Scripts plus a hub | Thousands of hosted apps | Few, built in | Generic HTTP plus files |
| AI | AI Agent cluster node, MCP client and server tools | Community nodes | AI pieces | AI as activities | AI in scripts | AI steps | none | none |
| Extensibility | TypeScript nodes | JavaScript nodes | TypeScript pieces | SDKs in several languages | Python, TypeScript, Go, SQL scripts | Limited code steps | Ruby agents | Data-only plugins |
| Desktop and local-first | Self-host server; desktop app discontinued | Local runtime | Self-host | Self-host server | Self-host | Cloud only | Self-host | **Native desktop plus CLI, offline** |
| Security | Credentials encrypted in the database; RBAC in paid tiers | Admin authentication | Credential encryption | mTLS, namespaces | Workspaces, RBAC | SaaS controls | Basic | **Per-workflow grants with exact-definition binding (capability-bound proposed); OS keyring; cap-std** |
| Reliability | Queue mode with workers (Redis) | In-memory flows | Queue workers | Durable replay (best in class) | Durable queue | SaaS | Delayed-job queue | Saved after each step; reviewed resume |
| Licence | Sustainable Use License (fair-code, not OSI) | Apache 2.0 | MIT core | MIT | AGPLv3 core | Proprietary | MIT | Proprietary (`LicenseRef-Proprietary` in Cargo.toml; `UNLICENSED` in package.json) |

**Adopt**
- Temporal-style idempotency discipline: a clear split between deterministic orchestration and side-effecting activities. nodin's checkpoint-and-skip model is already close to this.
- n8n's generic HTTP node plus credential types.
- Activepieces' typed "piece" descriptors.
- Windmill's script-as-node with typed inputs.
- MCP client and server support for AI interoperability.

**Adapt**
- Queue mode: use SQLite first, then an optional PostgreSQL backend; no Redis dependency for local use.
- AI Agent node: agents call workflow tools only through the engine's grant checks; see [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md).

**Avoid**
- Unsandboxed JavaScript function nodes inside the core process (Node-RED and the classic n8n Code node).
- Storing secrets encrypted in the application database with a key held in the same environment; nodin's OS-keyring model is stronger.
- Hosted-only design.
- A full Temporal-style replay engine, which would require deterministic workflow code that a visual tool does not need.

**Realistic ways for nodin to stand out**
1. A **local-first native desktop with a real CLI**: offline, single binary, no server to run.
2. **Least-privilege by default**: per-workflow, capability-bound (proposed), reviewable grants, extended to AI agents.
3. **Reviewed recovery** with explicit side-effect acknowledgement.
4. **OS automation** inside a consent model, which hosted competitors cannot offer.

## 4. Areas that could not be verified

- Windows and macOS desktop UI behaviour, and real OS keystore behaviour on Windows and macOS. CI builds these platforms but does not drive the UI or run the opt-in keystore tests.
- Installation of packages on Windows and macOS. Only the Ubuntu DEB has been installed and launched locally.
- Performance beyond the earlier local benchmark recorded in RUST-STATUS (100 runs × 1,000 mapped items). No large-graph or long-history load test exists.
- Competitor details beyond the spot-checks listed in §3.
