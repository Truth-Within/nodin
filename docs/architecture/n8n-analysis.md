# NodusWithin reference analysis: n8n

Research date: 2026-11-09. This is a bounded architectural investigation, not an exhaustive audit of n8n internals. The implementation of nodin is original. No n8n source, assets, trademarks or enterprise modules are incorporated.

## Ownership boundary

The repository's [license](https://github.com/n8n-io/n8n/blob/master/LICENSE.md) distinguishes its Sustainable Use License, separately licensed enterprise files and third-party material. Public source availability does not grant unrestricted commercial redistribution. NodusWithin therefore reimplements general workflow concepts independently. Original nodin code remains private with its license decision recorded separately. Dependency declarations and available notice texts are inventoried under `docs/development`; uncached packages are identified rather than presumed reviewed.

## Major interactions

n8n separates workflow definitions, node contracts, execution and presentation. Its [node base-file documentation](https://docs.n8n.io/integrations/creating-nodes/build/reference/node-base-files/) distinguishes declarative from programmatic connectors. This is useful for a platform with both simple request adapters and richer integration behavior; it does not imply arbitrary connector code is safely isolated. nodin presently exposes only a small built-in Rust node catalog, and has not ported the prototype's plugin runtime.

In [queue mode](https://docs.n8n.io/hosting/scaling/queue-mode/), a main process accepts trigger activity, puts execution identifiers into Redis and delegates work to workers that read and update persistent database records. Queue notifications and persisted execution data have different responsibilities. nodin currently uses a local SQLite store and a sequential interval service. Distributed leases, worker authentication, delivery deduplication and external binary storage are future work; adding a queue alone would not make side effects exactly-once.

n8n's [data contract](https://docs.n8n.io/data/data-structure/) uses item arrays with JSON and optional binary material. Item processing and field mapping are central semantics. nodin uses a JSON value per node plus explicit mapping; therefore an n8n graph cannot be treated as compatible solely because its nodes and edges can be parsed. Binary streaming and item lineage would need explicit contracts and tests before an importer could claim broader equivalence.

## Feature investigation and independent implementation boundary

| Area | Reference concepts investigated | nodin consequence |
|---|---|---|
| Definitions and serialization | Portable workflow JSON and node parameters | Versioned native JSON; reject unknown node types |
| Triggers and actions | Trigger activation differs from ordinary execution | Manual nodes and interval service currently available |
| Visual editing | Canvas represents actual connections and parameter configuration | React Flow editor persists the real engine graph |
| Node execution contracts | Declarative/programmatic node implementations | Built-in Rust operations; stable external protocol still needed |
| Expressions | Parameter expressions refer to execution data | Reference lookup only; no JavaScript evaluation |
| Data passing | Item arrays, JSON and binary fields | Native JSON contract is different and documented |
| Branching | Conditional outputs affect downstream paths | True/false ports with skipped downstream nodes |
| Loops | Iteration and batched processing | Bounded map; graph cycles rejected |
| Scheduling and events | Trigger processes can schedule work | Fixed intervals; no cron or event listener adapters |
| Webhooks | Incoming events create executions | Not implemented in Rust |
| Credentials | Credential references separate workflow structure from secret storage | Rust vault pending; do not embed secrets in workflows |
| Integrations | Node packages supply operations and schemas | Eight currently available Rust node types |
| Persistence | Definitions and execution records have separate lifecycles | SQLite workflows, versions and run records |
| Errors and retries | Failures need visible execution state | Retry/backoff, failed and timed-out states |
| History | Execution outputs support inspection and debugging | CLI and desktop read shared recent run history |
| Queue management | Dispatch identifiers and database execution records are separate | Durable distributed queue not yet implemented |
| Workers | Workers need shared data and correct configuration | No remote worker claim |
| AI orchestration | AI capabilities need tool/data contracts and provider configuration | Not implemented in Rust; external providers not connected |
| Custom nodes | Packages and node definitions enable extensibility | Language-neutral SDK is an outstanding milestone |
| Deployment | Process configuration depends on deployment mode | Native CLI, Tauri shell and optional detached local process |
| Observability | Inspect executions and process failures | Persisted results and service log; no telemetry backend |
| Templates | Reusable definitions accelerate workflow creation | One reproducible Rust example |
| Import/export | JSON transfer requires credential and version care | Native import/export; no Rust n8n converter yet |
| Third-party extensions | Dependencies and execution trust need review | Host code unavailable by default |

For detailed reference behavior, see [expressions](https://docs.n8n.io/code/expressions/), [flow logic](https://docs.n8n.io/flow-logic/), [workflow import/export](https://docs.n8n.io/workflows/export-import/) and [credential encryption configuration](https://docs.n8n.io/hosting/configuration/configuration-examples/encryption-key/). The table states concepts investigated; it does not assert a complete source-level trace of every referenced subsystem.

## Extension opportunities

NodusWithin's proposed differentiators are a native local runtime, explicit OS capabilities, language-neutral integration boundaries and platform-specific accessibility automation. These are design goals, not evidence that all adapters exist. Tauri reuses the same engine library as the CLI; each OS will receive adapters rather than a separate workflow engine. Stronger file/process/network boundaries, workflow resumption, native credential providers, testable plugin permissions and reproducible installer/runtime validation should precede broad integration expansion.

The initial benchmark measures one persisted JSON-map workload on a single Fedora machine. It cannot establish that Rust is faster than n8n, Python, Node.js or another engine across arbitrary workloads. Future evaluation should include HTTP latency, large file streaming, concurrent scheduled work, startup, memory and cancellation under load.
