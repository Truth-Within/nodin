# Integration ecosystem roadmap

**Status:** Planning proposal, revision 2 (audit reconciliation, 2026-12-19). It has not been reviewed.

**Depends on** ([MASTER_DEVELOPMENT_ROADMAP.md](MASTER_DEVELOPMENT_ROADMAP.md)):
- Hard:
  - C: registry and capability model.
  - J1: credentials and OAuth.
  - I: binary data and blobs.
- Soft:
  - E: needed only for trigger-based integrations.
  - The H1 tracing foundation.

**Decisions:** ADR-016 (egress and DNS controls), ADR-017 (portable credential references), ADR-022 (SDK licensing). ADR-016 and ADR-017 were approved on 2026-12-19; ADR-022 remains an open business decision.

## 1. What exists today

| Integration | Capability | Limits (verified in source) |
|---|---|---|
| `http.request` | GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS to **one** granted origin per workflow, with an optional JSON body and an optional bearer credential | No custom headers, query builder, form, multipart or binary bodies. Redirects refused. 1 MiB request and response limit. Response must be UTF-8. Timeout 0.01–300 s. Host names are resolved at request time with no address-range checks (see ADR-016). (`crates/nodin-core/src/http.rs`) |
| `file.read`, `file.create`, `file.list`, `file.mkdir` | UTF-8 text inside **one** granted folder per workflow | 1 MiB limit. Listings stop at 1,000 entries. `create` never overwrites. No delete or move. (`filesystem.rs`) |
| Declarative plugins | Parameter presets over `data.identity`, `data.set` and `data.map` | No I/O and no permissions. (`plugins.rs`) |

Grants today use exact-definition binding. The proposed capability-bound model ([TARGET_ARCHITECTURE.md §7.1](TARGET_ARCHITECTURE.md#71-capability-bound-grants)) is a prerequisite for any workflow that combines several integrations.

## 2. Principles

1. **Generic first.** A strong HTTP and GraphQL layer plus declarative API wrappers covers the long tail. Native integrations are reserved for protocol work (SMTP, IMAP, database drivers, S3 signing), complex authentication, and triggers.
2. **Every integration is a registry node.** Each declares a schema, its origins, its credential types, its rate-limit hints, an `idempotent` flag and a compatibility range.
3. **Grants come from declarations.** Installing an integration proposes `net.http` grants for its declared origins. Each grant is confirmed natively and is capability-bound.
4. **No universal-coverage promise.** Services without a stable public API, or whose terms forbid automation, are not supported natively.
5. **Every integration has a maintenance owner** (§6).

## 3. Generic capabilities (first part of Milestone F)

| Capability | Requirement |
|---|---|
| HTTP v2 | Header allow-list; query, form and multipart bodies; binary data through blobs; pagination helpers; optional per-grant redirect policy that stays inside the grant set; size limit per grant |
| Egress and DNS controls | Resolve, check every resolved address, then connect to the checked address. Non-public ranges are denied unless named explicitly (ADR-016). |
| Rate limiting | Engine-enforced token buckets per origin and per credential. Declared limits are respected. `Retry-After` is honoured. Back-pressure feeds into job scheduling (H1). |
| Idempotency keys | Sent where the API supports them, derived from the run, the node and a stable key. |
| GraphQL | Query and variables; error mapping; cursor pagination |
| Authentication | Bearer, API key, Basic, OAuth 2.0 authorization code with PKCE, client credentials, refresh (J1) |
| Declarative API wrappers | Manifest v2 with HTTP templates, expression-mapped parameters and declared origins |

## 4. Proposed catalogue and priorities

Scores run from 1 to 5. A higher score is better:
- **Value:** usefulness to users.
- **Cost:** cheapness to implement.
- **API:** quality of the service's API.
- **Burden:** low maintenance burden.

An **integration family** is one service or protocol. It counts towards a target only when it has **at least one action or trigger node, a credential type (where applicable), generated documentation, offline fixture tests, a named maintainer and a declared compatibility range**. Individual nodes do not count separately.

| Wave | Family | Examples | Value | Cost | API | Burden | Native or generic | Notes |
|---|---|---|---|---|---|---|---|---|
| 1 | Generic HTTP v2 and GraphQL | none | 5 | 4 | n/a | 4 | Native core | Infrastructure. Not counted as a family. |
| 1 | Email | SMTP send, IMAP read and poll | 5 | 3 | 5 | 4 | Native | Protocol work |
| 1 | Chat notifications | Slack, Discord and Microsoft Teams webhooks; Telegram Bot | 5 | 5 | 5 | 4 | Declarative | Each service is a separate family |
| 1 | Databases | PostgreSQL, MySQL/MariaDB, SQLite | 5 | 3 | 5 | 4 | Native | Connection credential type; grant per host and port |
| 1 | Developer platforms | GitHub, GitLab | 4 | 4 | 5 | 3 | Declarative plus triggers | none |
| 1 | Object storage | S3-compatible storage | 4 | 3 | 5 | 4 | Native (SigV4) | Needs blobs |
| 1 | Feeds | RSS and Atom | 4 | 5 | 5 | 5 | Native parsing | Polling trigger |
| 2 | Productivity suites | Google Workspace, Microsoft 365 (Graph) | 5 | 2 | 4 | 2 | Native plus OAuth | App verification required |
| 2 | Project tools | Jira, Linear, Notion, Trello, Asana | 4 | 4 | 4 | 3 | Declarative | none |
| 2 | Communication APIs | Twilio, SendGrid, Mailgun | 3 | 4 | 5 | 4 | Declarative | none |
| 2 | Message queues | MQTT, NATS, AMQP, Kafka | 4 | 2 | 5 | 3 | Native | Triggers plus publish |
| 2 | AI providers | see [AI_AGENT_ARCHITECTURE.md](AI_AGENT_ARCHITECTURE.md) | 5 | 3 | 4 | 3 | Native abstraction | Counted under AI maturity, not here |
| 3 | CRM and business | HubSpot, Salesforce, Stripe, Shopify, Airtable | 4 | 3 | 4 | 2 | Declarative or community | none |
| 3 | Cloud infrastructure | AWS (beyond S3), GCP, Azure, Cloudflare, the Kubernetes API | 3 | 2 | 5 | 2 | Community or generic | Prefer CLIs run through the process runner under its own grant |
| 3 | Social | X, LinkedIn, Mastodon, Bluesky | 2 | 3 | 2–4 | 1 | Community | Volatile terms |
| 3 | Vector databases | Qdrant, pgvector, Chroma | 3 | 4 | 4 | 3 | Native or declarative | With G |

**Wave-1 count:** email counts as 1 (SMTP and IMAP together), Slack, Discord, Teams and Telegram as 4, PostgreSQL, MySQL and SQLite as 3, GitHub and GitLab as 2, S3 as 1, and RSS as 1. That makes **12 families**. The target of 25 for AI and integration maturity (INT-1) needs those 12 plus 13 or more from waves 2 and 3.

## 5. Official and community tiers

| Tier | Maintainer | Requirements |
|---|---|---|
| Built-in | Core team | Ships in the binary; full CI coverage |
| Official package | Core team | Signed, versioned, fixture-tested, documentation generated |
| Verified community | Third party | Signed by a trusted publisher key; automated policy checks; reviewed |
| Community | Third party | Signed by its publisher; installed with explicit trust; sandboxed |
| Private or organisational | Organisation | Organisation key in that organisation's trust store |

Revocation of keys and packages follows ADR-015: a local list from C onward, and a remote signed feed in O.

## 6. Compatibility, versioning and deprecation policy

- **Versioning:** each integration package uses semver. A breaking change to a node's parameters or outputs means a new major version. Workflows pin `type@version`, so existing workflows keep their pinned major version.
- **Compatibility range:** each package declares the engine and SDK versions it supports. Installing an incompatible package is refused with a clear message.
- **Upstream API versions:** each package records the API version it targets. A daily or weekly opt-in live check reports drift. Fixtures are refreshed when the upstream API changes.
- **Deprecation:**
  1. Announce the deprecation in the catalogue and the release notes, and show a warning on affected nodes in the editor.
  2. Keep the deprecated version installable and runnable for at least two minor releases after a replacement is available.
  3. Then mark it `retired`. It stays inspectable in run history but cannot be added to new workflows.
- **Orphaned integrations:** an official package without a maintainer for two releases moves to community tier, with a warning shown.

## 7. Credential and export portability

- Credentials are referenced by **alias and type** (ADR-017). Exported workflows carry `credentialRefs` with no secrets.
- On import, each alias is mapped to a local credential of the same type, or flagged as missing. Grants are never exported and must be given again.

## 8. Developer SDK requirements (from Milestone C)

- Descriptor schema; code generation for Rust and for WASM guests.
- Host APIs (HTTP, blob, credential handle, logging), each checked by the engine.
- `n3n plugin test`, with recorded fixtures.
- `n3n plugin pack --sign`; a manifest linter.
- Versioning and deprecation rules (§6). SDK licensing depends on ADR-022.

## 9. Acceptance for the first integration wave

These criteria are measured under INT-1 to INT-5 in [PRODUCT_MATURITY_AND_ACCEPTANCE.md](PRODUCT_MATURITY_AND_ACCEPTANCE.md#23-ai-and-integration-maturity). In summary:
- All 12 wave-1 families meet the family definition in §4.
- At least one trigger (an IMAP poll or a GitHub webhook) is proven end to end: at-least-once delivery, deduplication by key, visible in history.
- Egress tests pass for private, metadata and rebinding addresses.
