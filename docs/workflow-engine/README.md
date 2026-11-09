> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# Workflow specification and execution
Schema version 1 uses id, name, description, nodes, connections, triggers, variables, settings, permissions and metadata. Nodes contain id, type, parameters, position, optional retry {attempts,backoff}, and breakpoint. Connections contain from, to and optional port (out, true, false). The hello example is a portable reference.

Validation enforces node identity, known types, edge references, bounded graph size and acyclic topology. JSON is the only current port type. Unknown schema versions are rejected rather than guessed. triggers is reserved metadata; interval schedules are configured independently through the engine.

A ready node waits for all upstream nodes to settle. Skipped branches do not contribute input. One live upstream value is passed directly; multiple values form an array. A conditional emits {condition,value}; true/false handles route according to condition. A node with only inactive incoming paths is skipped.

Runs transition queued → running → succeeded/failed/timed_out/cancelled/waiting_approval. Recovery additionally uses interrupted. There is no separate partial-completion status; inspect per-node records. Two workflows can execute concurrently, but nodes in a workflow execute sequentially. Data map provides bounded iteration; general graph loops and subworkflows are not implemented.

Completed outputs are durably recorded. Manual resume skips succeeded/skipped nodes. A crash during an external operation leaves uncertainty; users must inspect effects before retrying. Automatic retries can repeat side effects and should only be enabled for safe/idempotent nodes. Recent-run idempotency keys cover the latest 100 recorded runs, not an unlimited deduplication ledger.

The importer maps only n8n Manual Trigger and No Operation nodes with default connections. Unsupported nodes/ports produce an explicit report. This is not general n8n compatibility.
