# nodin target architecture

**Status:** Planning proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed. Every structural choice here is an entry in [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md) (ADR-nnn). The owner approved the register's recommendations on 2026-12-19; ADR-022 remains open.

Related documents:
- Evidence for the current state: [FULL_CAPACITY_GAP_ANALYSIS.md](FULL_CAPACITY_GAP_ANALYSIS.md)
- Milestones: [MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md)

**Principle: evolve, do not rewrite.** Keep:
- the shared Rust core and SQLite for local use;
- the Tauri desktop app and the Clap CLI;
- OS-keyring secrets;
- cap-std filesystem access;
- reviewed recovery.

Replace one seam at a time, behind tests that already exist.

**Terminology used across all roadmap documents**

| Term | Meaning |
|---|---|
| **Exact-definition binding** | The *current* grant model. Each grant stores the full serialized, plugin-expanded workflow and is valid only while that string still matches. |
| **Capability-bound grant** | The *approved target* model (ADR-005, §7.1), delivered in B.1. A grant is valid while the workflow's capability fingerprint for that grant is unchanged. |
| **Tier 1 / 2 / 3** | Product tiers (ADR-011): local-first; supported headless server; distributed execution (optional). |
| **At-least-once delivery** | An event may be processed more than once. Deduplication by key makes the *processing* effectively once for that source. nodin never claims exactly-once *external side effects*. |

## 1. Current architecture

```mermaid
flowchart LR
  subgraph Desktop["nodin desktop (Tauri process)"]
    UI["React + React Flow UI"] -- "invoke engine_call(method, payload), 27 methods" --> IPC["tauri engine_call"]
    IPC --> E1["Engine (in-process)"]
  end
  subgraph CLI["n3n CLI process"]
    C["Clap commands"] --> E2["Engine (in-process)"]
    S["n3n up / serve: interval scheduler"] --> E2
  end
  E1 --> DB[("SQLite WAL: nodin-rust.sqlite")]
  E2 --> DB
  E1 --> LK["run-locks and rust-engine.lock"]
  E2 --> LK
  E1 --> KR["OS keyring"]
  E2 --> KR
  E1 --> FS["Granted folder (cap-std)"]
  E2 --> FS
  E1 --> NET["Granted HTTP origin (reqwest, Rustls)"]
  E2 --> NET
```

How the current architecture works:
- Each process opens its own `Engine` on the same database file.
- Processes coordinate through SQLite transactions, approval claims (`UPDATE … WHERE status='waiting_approval'`) and per-run OS file locks.
- A run executes inside whichever process started it.

## 2. Strengths and debt

**Strengths:**
- a small, readable core;
- rules in one place;
- immutable run snapshots;
- atomic cancellation and approval claims;
- capability-style file access;
- honest tests running on four platforms.

**Debt:**

| Debt | Consequence | Addressed in |
|---|---|---|
| Hard-coded dispatch | New nodes need edits in several places; no third-party extension | §4, C (ADR-001) |
| Every checkpoint rewrites the whole run JSON | Write cost grows with the square of the node count | §3.3, H1 (ADR-003) |
| One `Mutex<Connection>` with synchronous SQLite calls on Tokio threads | Contention; async worker threads get blocked | §3.3, H1 |
| Exact-definition binding, keyed by workflow, one grant per kind | Layout edits invalidate grants; only one folder and one origin per workflow | §7.1, B.1 (ADR-005) |
| Single `engine_call` IPC | Any webview script can reach every method | §7.2, B.1/C (ADR-006) |
| Whole-string path expressions; missing path becomes `null` | Weak control flow; silent errors | §5, D (ADR-007) |
| The scheduler runs only in `n3n serve`; runs belong to the process that started them | Desktop has no triggers; closing the desktop interrupts runs | §3.2, H1 (ADR-004) |
| No schema-version gate when opening the database | An older binary could write to a newer schema | §3.4, B.1 (ADR-013) |

## 3. Runtime evolution

### 3.1 Target topology (Tier 1)

```mermaid
flowchart LR
  D["Desktop UI"] -->|"scoped Tauri commands"| DBK["Desktop backend"]
  DBK -->|"local RPC: socket or named pipe plus per-user token"| API
  CL["n3n CLI"] -->|"local RPC"| API
  CL -.->|"fallback: in-process engine, same claim protocol"| CORE
  DBK -.->|"fallback: in-process engine, same claim protocol"| CORE
  subgraph SVC["nodin service (one per user and NODIN_HOME)"]
    API["Command API and run event stream"] --> Q["jobs table"]
    WK["wakeups: due waits, schedules, retry backoff"] --> Q
    TR["Trigger sources (E): cron, webhook, poll, fs watch"] --> IN["event_inbox"] --> Q
    Q --> WP["Worker pool (bounded concurrency)"]
    WP --> CORE["nodin-core: ready-queue scheduler and node registry"]
    CORE --> SB["Sandbox hosts: WASM, isolated process"]
  end
  CORE --> DBX[("SQLite: runs, node_runs, run_events, jobs")]
  CORE --> BLOB["Blob store: sha256 content-addressed"]
```

### 3.2 Executor ownership protocol

Status: ADR-004, approved 2026-12-19. Delivered in H1.

| Concern | Specification |
|---|---|
| **Service ownership** | At most one service per user per `NODIN_HOME`. It holds `rust-engine.lock`, which exists today, and publishes its RPC endpoint and an access token in `service.json`. Permissions: 0600 on Unix, a user-only ACL on Windows. While the service runs, it is the only process that claims jobs, unless a client is in an explicit fallback (below). |
| **Submission** | Clients call `enqueue(workflow_id, input, trigger)`. The service inserts a `runs` row and a `jobs` row in one transaction and returns the run id. Clients follow progress through the run event stream. |
| **Atomic claiming** | `UPDATE jobs SET state='claimed', owner=?, lease_expires_at=now+L WHERE id=(SELECT id FROM jobs WHERE state='queued' AND available_at<=now ORDER BY priority, available_at LIMIT 1) RETURNING id, run_id`. This is one statement inside an `IMMEDIATE` transaction; the bundled SQLite 3.54 supports `RETURNING`. |
| **Exclusive execution lease** | The claimer holds the database lease (`owner`, `lease_expires_at`) **and** the per-run OS file lock (`run-locks/<uuid>.lock`, exists today). Executing a run requires both. The file lock proves a live process on this machine; the database lease extends to remote workers in Tier 3. |
| **Heartbeats** | The owner renews the lease every L/3 (proposed L = 30 s). Each renewal checks that `owner` is unchanged (compare-and-set). A worker that fails to renew stops before its next node and does not commit further results. |
| **Crash recovery** | A job is *orphaned* when its lease has expired **and** its run file lock can be acquired. The service then marks the run `interrupted`. If every node that has not finished is declared `idempotent` and policy allows automatic retry, the run is requeued. Otherwise it waits for reviewed resume, as today. Completed node rows are never re-executed. |
| **Duplicate execution prevention** | Atomic claim, plus lease compare-and-set, plus the OS file lock, plus node-level commit (a node's result is written only if the lease is still held). Side-effecting integrations add idempotency keys derived from `(run_id, node_id, attempt-independent key)` where the remote API supports them (F). |
| **In-process fallback** | If no service responds, the CLI (`n3n workflow run`, and `--offline` explicitly) and the desktop (a setting, default "ask") execute in-process. They use the **same** jobs, lease and file-lock protocol, so a service started later cannot run the same job twice. |
| **Service unavailable** | The desktop shows a persistent banner: "Background service not running. Runs execute in this window and stop when it closes. Schedules and triggers are inactive." It offers **Start service**. The CLI prints a one-line notice on stderr. Triggers and wakeups never fire without the service; this is documented and tested. |
| **Shutdown** | `n3n engine stop` (exists today) becomes *drain*: no new claims, running nodes finish or reach the stop deadline, then leases are released. |

### 3.3 Storage and execution engine

Status: ADR-003, ADR-014. Delivered in H1.

- **Tables:**
  - `runs`: status, version pins (§8.1), timestamps, trace id.
  - `run_snapshots`: the immutable definition, written once.
  - `node_runs`: one row per node per attempt, with status, timing, error and either an inline output (at most 64 KiB) or a blob reference.
  - `run_events`: append-only.
- A checkpoint becomes a single-row write, so its cost is roughly constant per node.
- `runs()` and `run_record()` rebuild today's JSON shape, so existing clients and tests keep working.
- **Database access:** a dedicated database thread, or a small pool for readers, behind async channels. No blocking SQLite calls on Tokio worker threads.
- **Cancellation:** notified through an in-process channel, with the database row kept as the authority across processes. This replaces the 50 ms polling.
- **Scheduler:** a ready queue. Nodes whose live inputs are satisfied run concurrently, up to both a per-run limit and a global limit. Branch, skip and merge semantics stay as specified in D.
- **Resource budgets** (ADR-related requirement, H1; sandbox limits in I):

| Budget | Scope | Default (proposed) |
|---|---|---|
| Wall time | run (exists: `settings.timeout`), node (D) | 3600 s run; inherit for node |
| Output size | node (exists: 4 MiB), run total | 4 MiB node; 64 MiB run |
| Concurrency | per run, per workflow, global | 4 / 2 runs / 8 |
| Map/loop items | node (exists: 10,000 for map) | 10,000 |
| CPU and memory | sandboxed nodes (I) | per descriptor, capped by policy |
| Model tokens and cost | AI nodes (G) | per node and per workflow |

### 3.4 Database reliability

Status: ADR-013. Delivered in B.1 (version gate) and H1.

| Topic | Rule |
|---|---|
| **SQLite WAL limits** | One writer at a time and many concurrent readers. The database file and its WAL must be on a local filesystem; network filesystems are unsupported, as already noted in `recovery.md`. Long-lived readers can delay WAL checkpoints, so readers use short transactions and the service runs periodic `wal_checkpoint(TRUNCATE)` when idle. `busy_timeout` stays at 5 s or more and every write runs in short transactions. |
| **Ownership** | When the service runs, it is the only writer of `runs`, `node_runs`, `jobs`, `wakeups` and `event_inbox`. Clients write definitions, grants and credentials through service RPC. The fallback mode writes directly under the same transactions. |
| **Migration safety** | Each migration runs in one transaction together with its `migrations` row; SQLite DDL is transactional. Before migrating, the engine takes an online backup to `backups/pre-migration-<version>-<time>.sqlite`. |
| **Version gate** | A binary refuses to open a database whose highest migration is newer than it knows ("created by a newer nodin"). This check is missing today (risk M-11). |
| **Interrupted migration** | Schema migrations roll back automatically because they are transactional. Data migrations that are too long for one transaction (the H1 run normalization) use copy-then-swap: write new tables while recording progress markers, verify row counts and checksums, swap inside one transaction, and keep the old tables until the next successful start. A restart continues from the last marker. |
| **Backup and restore** | `n3n backup PATH` uses SQLite's online backup API plus a manifest and copy of the referenced blobs. `n3n restore PATH` restores only into an empty or new `NODIN_HOME`, after checking integrity and versions. **Keyring secrets are not included**: credentials are listed as needing re-entry, and grants are restored only if their credentials exist. |
| **Blob integrity** | Writes go to a temporary file, then fsync, then rename. Reads verify the SHA-256 hash. A mismatch fails the read with an integrity error and is reported by `n3n doctor`. |
| **Retention** | A policy per workflow (maximum age and/or count; pinned runs exempt) is enforced by a background sweep. Deleting a run deletes its node rows and blob references; unreferenced blobs are then garbage-collected. Deleting a workflow still keeps its history, under the existing deletion policy, until retention removes it. |

### 3.5 Later tiers

- **Tier 2, N1:** `n3n serve --api` on one machine, with authentication (ADR-018).
- **Tier 3, N2, optional:** a `Store` trait with a PostgreSQL backend, and remote workers using the same claim and lease protocol, with network leases replacing the OS file lock. Kubernetes manifests are packaging only.

## 4. Unified node registry and plugin runtime

Status: ADR-001, ADR-002, ADR-015. Delivered in C and I.

```mermaid
classDiagram
  class NodeDescriptor {
    +String id
    +String version
    +String category
    +Json parameter_schema
    +Json output_schema
    +List ports
    +List capabilities
    +bool idempotent
    +String runtime
  }
  class NodeHandler {
    <<interface>>
    +validate(params) Result
    +execute(ctx, input) Result
  }
  class Registry {
    +register(descriptor, handler)
    +resolve(id, versionReq)
    +catalog()
  }
  Registry --> NodeDescriptor
  Registry --> NodeHandler
  NodeHandler <|.. BuiltinHandler
  NodeHandler <|.. DeclarativeHandler
  NodeHandler <|.. WasmHandler
  NodeHandler <|.. ProcessHandler
```

- **Built-in nodes:** the 13 existing types, ported without behaviour change.
- **Declarative plugins:** today's data-only manifests, later extended with HTTP templates for API wrappers.
- **WASM components:** the default for third-party code. No ambient authority: every host capability (HTTP, file handle, credential handle, logging) is a host function checked against the workflow's grants.
- **Process plugins:** only behind a separate `process.execute` grant, and never inside the core process. Isolation differs by operating system (§6).
- **Plugin trust (ADR-015):**
  - ed25519-signed packages and a local trust store;
  - a local revocation list checked at install, at load and at run;
  - a revoked plugin blocks new runs while existing run snapshots stay inspectable;
  - unsigned local data-only plugins are allowed and clearly labelled.
- **Language recommendation:** Rust for built-ins and official nodes. Community plugins as WASM components, with TypeScript and Python reaching the plugin model through component toolchains first and the process runner as an explicit escape hatch. No embedded JavaScript engine in the core process.

## 5. Expression and control-flow model

Status: ADR-007, ADR-010. Delivered in D.

- **Expressions:**
  - a sandboxed, bounded language with no I/O;
  - interpolation inside strings, operators, a fixed function library and strict mode;
  - the existing whole-string `{{path}}` form keeps its meaning.
- **Control flow (owned by the engine):**
  - `logic.if` gains operators and condition groups;
  - `logic.switch`;
  - `flow.loop`: scoped sub-graphs, not cycles, with an iteration limit;
  - `flow.merge` modes;
  - an `error` port on every node and per-workflow error handlers;
  - `flow.subworkflow`, pinned to a version with a depth limit;
  - a set-variable node;
  - per-node timeouts;
  - classification of errors into retryable and non-retryable.
- **Durable waits: split of responsibility (ADR-010)**

```mermaid
flowchart LR
  subgraph D["Milestone D: semantics"]
    W["flow.wait node"] --> ST["persisted state: waiting_timer or waiting_event, with wait_id, due_at and token"]
    ST --> RW["engine entry: resume_wait(run, wait_id, payload)"]
  end
  subgraph H1["Milestone H1: durable infrastructure"]
    WU["wakeups table and service timer loop"] -->|"due"| RW
    WU --> JQ["job enqueue and claim"]
  end
  subgraph E["Milestone E: event sources"]
    SRC["cron, webhook, poll, fs watch"] --> INB["event_inbox (dedup)"]
    INB -->|"new run"| JQ
    INB -->|"event wait token"| RW
  end
```

- Before H1 lands, `flow.wait` can be resumed only explicitly (CLI or tests), and `flow.delay` remains the in-memory short delay. No second timer system is built.

## 6. Code execution sandbox

Status: ADR-002. Delivered in I.

| Layer | Mechanism | Guarantees |
|---|---|---|
| Default | WASM component (wasmtime) | Fuel or epoch CPU limits, memory cap, no WASI filesystem or network without a handle |
| Escape hatch | Process runner with a `process.execute` grant | Exact binary path, argument policy, working directory inside a folder grant, environment allow-list, timeout, output caps |
| Linux isolation | Landlock (filesystem), seccomp or bubblewrap where available, no-new-privileges, rlimits | Documented per kernel feature; refuses to run if a required feature is missing, unless the user explicitly accepts reduced isolation |
| Windows isolation | Job objects (CPU, memory, kill-on-close), restricted token or AppContainer | Network denial needs AppContainer; documented |
| macOS isolation | `sandbox-exec` profiles (deprecated by Apple but functional) or App Sandbox helper; rlimits | The weakest platform. The UI states the reduced guarantees |
| Never | `eval` in the core process or webview; unrestricted shell | none |

## 7. Permission, grant and IPC model

### 7.1 Capability-bound grants

Status: ADR-005. Delivered in B.1.

**Grant record.** Each row has:
- `grant_id`, `workflow_id`, `capability`;
- `scope`;
- `alias`;
- `fingerprint`;
- `created_at`, `created_by` (client);
- `state` (`valid` or `invalid`).

| `capability` | Scope |
|---|---|
| `fs.read` | canonical root path |
| `fs.write` | canonical root path (implies read) |
| `net.http` | origin plus method set |
| `credential.use` | credential id |
| `process.execute` | from I |
| `ai.send` | from G |

**Several grants per workflow.** A workflow may hold any number of grants. A node selects which grant it uses through a parameter:
- `folder: <alias>` for file nodes;
- the URL's origin, which must match exactly one `net.http` grant;
- `credential: <id>` for credential use.

If the reference is ambiguous or missing, validation fails before the run starts.

**Canonical capability fingerprint.** SHA-256 over a canonical JSON encoding (sorted keys, normalized numbers, UTF-8 NFC) of the sorted list of *capability uses* that a grant covers. One capability use is:

| Node kind | Fields included | Fields excluded (presentation-only or non-access) |
|---|---|---|
| `file.read`, `file.list` | `type@version`, node id, `folder` alias, `path` template | `position`, name, description, notes, `retry`, UI metadata |
| `file.create`, `file.mkdir` | as above, plus the write intent | `text` (content), `position`, … |
| `http.request` | `type@version`, node id, `method`, `url` template, `credential` reference | `json` body, `timeout`, `position`, `retry`, … |
| Plugin and registry nodes (C onward) | `type@version`, publisher key id, the descriptor's declared capability parameters | everything the descriptor marks as non-capability |

Node ids are included so that a new node always counts as a new use. The workflow's `name`, `variables`, `settings`, node positions and any `extra` UI fields are excluded.

**Invalidation rules**
1. Adding a capability use, or changing any included field, changes the fingerprint and marks the covering grant `invalid` until it is granted again.
2. Removing a capability use narrows access. The grant is re-bound automatically to the new, smaller fingerprint, and an audit event is recorded. (Optional rule; part of ADR-005.)
3. Changing a node's position, a name or any excluded field never invalidates a grant. This fixes the runtime-confirmed defect.
4. A plugin version change (`type@version`) invalidates the grants that cover that node.

**Protection against accidental privilege expansion**
- A grant's scope (root, origin and methods, credential) is never widened by any edit or migration. Widening always means a new explicit grant with a native confirmation (§7.2).
- `fs.write` must be granted explicitly. It is never derived from adding a write node.
- At run time, every access is still checked against the scope: the path must stay inside the root under cap-std, and the request origin and method must match. The fingerprint only decides whether a grant may be *used*; it does not replace the run-time checks.

**Migration from exact-definition binding (B.1)**
1. Each `file_grants`, `http_grants` and `credential_grants` row becomes one grant with an **identical scope** and alias `default`.
2. If the stored definition equals the current saved plugin-expanded workflow (the grant is valid today), compute the new fingerprint from that workflow and set `valid`. Otherwise set `invalid`.
3. Existing file nodes without a `folder` parameter resolve to the alias `default` when there is exactly one folder grant.
4. Old tables are kept read-only for one release, for rollback analysis.
5. Tests cover each branch, including a "never wider" property test.

### 7.2 Desktop IPC and native confirmations

Status: ADR-006. Delivered in B.1 (confirmations) and C (scoping).

- Replace `engine_call` with separate Tauri commands grouped by capability, exposed through Tauri capability files.
- Granting, deleting, replacing credentials and installing plugins require a native dialog opened by Rust. Paths come from the OS folder picker, not from script input.

```mermaid
sequenceDiagram
  participant W as Webview
  participant R as Rust command grants_add_folder
  participant N as Native dialog
  participant E as Engine
  W->>R: grants_add_folder(workflow)
  R->>N: OS folder picker and consent text
  N-->>R: user choice
  R->>E: add grant (fs.read or fs.write, root, alias)
  E-->>R: grant id and audit event
  R-->>W: result
```

### 7.3 Network egress and DNS controls

Status: ADR-016. Delivered in F; organisation policy in J2.

- Resolve the host name, check **every** resolved address, then connect only to an address that passed the check, keeping SNI and the Host header. This defeats DNS rebinding between the check and the connect.
- Deny loopback, private (RFC 1918 and ULA), link-local, CGNAT, multicast and known cloud-metadata addresses unless the grant names that host or IP literally.
- Redirects stay refused by default. A future per-grant redirect policy may only follow redirects to origins inside the grant set.
- Rate limits per origin and per credential (token bucket) are enforced by the engine (F) and feed into job backpressure (H1).

## 8. Versioning, reproducibility and portability

### 8.1 Workflow versioning and reproducible execution

- Each run pins:
  - the definition version (the `versions` row id);
  - an immutable snapshot (exists today);
  - `type@version` for every node and the plugin package hashes (C);
  - the engine version;
  - the expression-language version (D).
- **Reproducible** means re-running a pinned snapshot with the same input and recorded external responses (fixtures) produces the same node outputs. This is tested for deterministic nodes. External services are not deterministic and are not claimed to be.
- Version list, diff and rollback: M. The engine already stores versions but exposes no read API.

### 8.2 Portable export and import (ADR-017)

- The export envelope contains `formatVersion`, the workflow, `requires` (node types and versions) and `credentialRefs` (alias, type, required scopes).
- Exports contain no secrets, grants, local paths or run history by default.
- Import validates, maps each credential alias to a local credential (or marks it missing), and always requires fresh grants.

## 9. Triggers and events

Status: delivered in E, on H1 infrastructure.

```mermaid
stateDiagram-v2
  [*] --> Registered: workflow activated
  Registered --> Listening: service starts source
  Listening --> Received: webhook, cron, poll or OS event
  Received --> Dropped: duplicate idempotency key
  Dropped --> Listening
  Received --> Persisted: written to event_inbox
  Persisted --> Queued: job enqueued (new run or resume_wait)
  Queued --> Running: job claimed under lease
  Running --> Done
  Running --> RetryWait: retryable failure
  RetryWait --> Queued: wakeup due
  Running --> DeadLetter: attempts exhausted
  Listening --> Deactivated: workflow deactivated or deleted
  Deactivated --> [*]
```

- Sources run only in the service.
- An event is persisted **before** it is acknowledged wherever the protocol allows, which gives at-least-once delivery and deduplication by key.
- Webhooks:
  - bind to loopback by default;
  - use a per-workflow secret path and token;
  - enforce size limits and rate limits;
  - public exposure through a relay or tunnel is opt-in and documented as a trust decision.

## 10. AI, observability, deployment

- **AI:** [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md).
- **Observability (ADR-009):**
  - H1 delivers `tracing` structured logs with rotation and redaction, the `run_events` table, per-node timing and a trace id per run.
  - K delivers OpenTelemetry export, dashboards, alerting, reports and AI cost dashboards.
- **Deployment:**
  - desktop bundles;
  - the per-user service registered at login (systemd user unit, LaunchAgent, Windows scheduled task);
  - Tier 2 server (N1);
  - Tier 3 (N2, optional);
  - signing, notarization and the updater in the independent signing track.

## 11. Decisions requiring approval

All are listed with their options, reasoning and status in [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md). None has been approved.
