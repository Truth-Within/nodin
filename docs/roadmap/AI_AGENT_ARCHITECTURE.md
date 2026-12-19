# AI and agent architecture

**Status:** Planning proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed.

**Current state:** no AI capability exists. See [FULL_CAPACITY_GAP_ANALYSIS.md, audit F](FULL_CAPACITY_GAP_ANALYSIS.md#audit-f-ai-and-agents).

**Planned in:** Milestone G of [MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md).

**Hard dependencies:**
- C: registry and capabilities.
- D: expressions and loops.
- I: data, blobs and sandbox.
- F: HTTP v2, credentials, egress controls and rate limits.
- H1: the tracing foundation (ADR-009).

**Soft dependency:** K, for dashboards and OpenTelemetry export.

**Decisions:** ADR-012 (data-sharing policy) and ADR-019 (vector store), both approved on 2026-12-19 (ADR-019 as a process: choose after a licence and security review). See [ARCHITECTURE_DECISION_REGISTER.md](ARCHITECTURE_DECISION_REGISTER.md).

## 1. Goals and non-goals

**Goals**
- Work with any provider, with local inference as a first-class option.
- Agents act only through workflow tools that the engine checks against grants and policies.
- Workflow data reaches an external model only when an explicit data-sharing authorization allows it.
- Reproducible traces and accountable token and cost usage.
- Interoperability through MCP as both client and server.

**Non-goals**
- Agents with ambient access to the machine.
- Sending secrets to models.
- Unattended agents without budgets.
- Assuming that a provider is trustworthy because it holds valid credentials.

## 2. Components

```mermaid
flowchart TB
  subgraph Engine["nodin-core"]
    REG["Node registry"]
    AG["ai.agent node: bounded loop"]
    LLM["ai.chat, ai.extract, ai.embed nodes"]
    DP["Data-sharing policy: classification, trust level, ai.send grant"]
    RD["Redaction pipeline"]
    POL["Tool policy and grant checker"]
    TR["Trace recorder (H1 tracing foundation)"]
  end
  subgraph Providers["Provider layer: ModelProvider trait"]
    LOC["Local: Ollama, llama.cpp server, LM Studio on loopback"]
    OAI["OpenAI-compatible HTTP endpoints"]
    ANT["Anthropic Messages API"]
    OTH["Other declarative adapters"]
  end
  subgraph Tools
    WT["Workflow tools: registry nodes, sub-workflows"]
    MCPC["MCP client: imported tools"]
  end
  subgraph Memory
    MS["Conversation memory"]
    VS["Vector store (ADR-019)"]
    ING["Ingestion: load, chunk, embed"]
  end
  MCPS["MCP server: selected workflows"]
  AG --> LLM
  LLM --> DP
  DP --> RD
  RD --> Providers
  AG -->|"tool call request"| POL
  POL -->|"allowed"| WT
  POL -->|"allowed"| MCPC
  POL -->|"ask"| APR["approval checkpoint (waiting_approval)"]
  AG --> MS
  AG --> VS
  ING --> DP
  LLM --> TR
  AG --> TR
  MCPS --> REG
```

### 2.1 Provider abstraction

The `ModelProvider` trait has three operations:
- `chat(messages, tools, response_format, params)`
- `embed(texts)`
- `capabilities()`: tool calling, JSON-schema output, vision, context size, data-retention statement

Providers are configured as credentials, with the key held in the keyring, plus a base URL. Every call goes through the same `net.http` grant and egress checks as `http.request` ([TARGET_ARCHITECTURE.md §7.3](TARGET_ARCHITECTURE.md#73-network-egress-and-dns-controls)).

**Routing** is configured per node: a primary model, fallback models, and rules such as "local first". Routing can never move data to a provider with a lower trust level than the data-sharing policy allows (§3.2).

### 2.2 AI nodes

| Node | Purpose |
|---|---|
| `ai.chat` | One call. Its structured output is validated against a JSON Schema and retried a bounded number of times if invalid |
| `ai.extract` | Extract structured data from text or documents |
| `ai.embed` | Produce embeddings |
| `ai.agent` | A bounded loop that calls tools |
| `ai.ingest`, `ai.retrieve` | Retrieval-augmented generation (RAG) pipeline |
| `ai.evaluate` | Score a node or sub-workflow against a dataset (§6) |

### 2.3 Agent execution model

- The loop runs inside one node execution, within `max_steps`, `max_tokens`, `max_cost`, `timeout` and an allowed tool list.
- Each tool call is a child node execution:
  - recorded as `nodes.<agent>.steps[i]`;
  - checkpointed after each step, so a crash resumes after the last completed tool call;
  - side-effecting tools follow the reviewed-recovery rules.
- Tools are registry nodes or sub-workflows with input schemas. An agent never holds more capabilities than the workflow's grants give it.
- Tool policy is `auto`, `ask` or `deny`. With `ask`, the run pauses as `waiting_approval` and shows the proposed call and its arguments, reusing the existing approval mechanism.
- Multi-agent setups work by using agents as tools (sub-workflows), within depth and budget limits.

### 2.4 Memory and RAG

- **Conversation memory** is stored per memory id. It is owned by a workflow and follows that workflow's deletion and retention policy.
- **Vector store:** chosen under ADR-019. Each entry inherits the classification of its source (§3.1).
- **Ingestion** reads files through folder grants, is idempotent by content hash, and sends text out for embedding only when the data-sharing policy allows it. Local embedding models are the default for data classified `confidential` or above.

### 2.5 MCP

- **Client:** see the trust and isolation rules in §3.5.
- **Server:** `n3n mcp serve` exposes workflows the owner selects. It uses stdio by default with local authentication, and each invocation is recorded as a normal run with its trigger set to `mcp`.

## 3. Data protection and security model

Keeping an API key out of prompts protects the key, **not the workflow data**. This model controls what data may leave the machine, where it may go and how long traces keep it.

### 3.1 Data classification

Each workflow has a classification. Individual fields can be marked more sensitive through expression annotations or node settings.

| Class | Examples | Default rule |
|---|---|---|
| `public` | Published content | Any provider allowed by the workflow's grants |
| `internal` (default) | Ordinary business data | Providers at trust level `approved-cloud` or higher |
| `confidential` | Customer personal data, contracts | `local` or `self-hosted` providers only, unless an explicit `ai.send` grant names the provider and the class |
| `secret` | Credentials, keys, tokens | Never sent to any model. Credential values are never readable as data, and the redaction pipeline blocks known secret patterns |

### 3.2 Provider trust levels

| Level | Meaning | Who assigns it |
|---|---|---|
| `local` | Runs on this machine (loopback) | Detected automatically, then confirmed by the user |
| `self-hosted` | Runs on infrastructure the owner controls | The owner, explicitly |
| `approved-cloud` | Third-party provider accepted by the owner, with its retention and training terms recorded | The owner, explicitly, per provider |
| `unapproved` | Any other endpoint | Default for new endpoints; data from `internal` upward is blocked |

### 3.3 Explicit data-sharing authorization

- **`ai.send` grant** (a capability-bound grant, [TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants)):
  - names the provider, the maximum data class and the purpose;
  - is required before any AI node in the workflow can send data externally;
  - its fingerprint covers the provider, model family, prompt templates and the fields they reference.
  - **Effect:** changing a prompt to include a new field invalidates the grant until it is approved again.
- **Local-only mode** (workflow or global setting): blocks every non-`local` provider whatever the grants say.
- **Organisation policy (J2):** an allow-list of providers per data class.

### 3.4 Redaction, minimisation and retention

- The redaction pipeline runs before every external call:
  - built-in detectors for keys, tokens, email addresses and card-like numbers;
  - user-defined field paths and patterns;
  - each match replaced with a stable placeholder;
  - optional re-substitution in the output for named fields only.
- Prompt templates include only the fields they reference. Whole objects are never sent implicitly.
- **Trace retention:** per workflow, prompts and responses are stored as one of:
  - full text;
  - redacted text;
  - hashes only (the default for `confidential`).

  Traces follow run retention (H1). Purging a run purges its traces and blobs.
- Provider responses are treated as untrusted data in every later step.

### 3.5 MCP trust and isolation

| Rule | Detail |
|---|---|
| Server trust | Each MCP server connection has a trust level (as in §3.2) and a pinned identity: the command path and hash for stdio servers, or the URL plus TLS for remote ones |
| Isolation | stdio servers run through the process runner (I) under a `process.execute` grant, with OS isolation. Remote servers need `net.http` grants and pass egress checks |
| Tool import | Tools are imported one at a time, each with a policy (`auto`, `ask` or `deny`). New or changed tool schemas need re-approval |
| Data flow | Arguments sent to an MCP tool are subject to the same classification and `ai.send` rules as model calls, according to the server's trust level |
| No credential passthrough | nodin credentials are never forwarded to MCP servers. A server that needs credentials uses its own |
| Untrusted output | Tool results are data. They cannot change policies, grants or the tool list |

### 3.6 Threats and mitigations

| Threat | Mitigation |
|---|---|
| Prompt injection triggers dangerous tools | Tool allow-list, per-tool policy, engine-enforced grants, budgets |
| Sensitive data sent to an untrusted provider | Classification, trust levels, `ai.send` grants, local-only mode, redaction |
| Exfiltration through tool calls (for example HTTP to an attacker's server) | Tools obey `net.http` grants and egress rules. Agents cannot reach origins that are not granted |
| Escalation through MCP | Per-tool import, process isolation for stdio servers, no credential passthrough |
| Runaway cost | `max_cost` and `max_tokens`, workflow spend caps, cost tracking |
| Behaviour nobody can review | Traces with retention controls |
| Poisoned RAG content | Retrieved text is labelled as data. Tools keep their own approval policies |

## 4. Observability

- The H1 foundation records each model call: provider, model, trust level, data class, input and output tokens, cost from a configurable price table, latency and finish reason.
- Each agent step records the tool, its arguments (redacted according to the trace retention setting) and the approval outcome.
- K adds OpenTelemetry export following the GenAI semantic conventions, plus cost dashboards.

## 5. Testing

- A deterministic mock provider, so tests need no network.
- **Canary leakage tests:**
  - Unique canary strings are placed in `confidential` and `secret` fields.
  - The tests assert that the mock provider never receives them when policy denies sending.
  - They also assert that redaction removes them when sending is allowed, and that traces under `hashes-only` never contain them.
- Permission denials for tools, origins, credentials and MCP tools.
- Budget exhaustion; crash and resume in the middle of an agent loop; structured-output retries.

## 6. Evaluation and regression testing

- **Datasets:** versioned input and expected-property pairs, stored with the workflow (no secrets).
- **Metrics:** exact or JSON-schema match, rule-based assertions, optional model-graded scores with a pinned grader model, latency, and token cost.
- **Regression gate:** `n3n ai eval WORKFLOW --baseline RUN_ID` fails when a metric drops beyond a threshold the owner configures. It can run in CI against recorded provider fixtures.
- **Model change protocol:** changing a model or provider in an AI node shows the most recent evaluation result and asks for a re-run before saving (warning by default; blocking under organisation policy in J2).

## 7. Acceptance criteria

These are criteria AI-1 to AI-7 in [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md#23-ai-and-integration-maturity). That document holds the authoritative measurable wording.
