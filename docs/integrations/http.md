# HTTP requests

The shared Rust engine implements `http.request` for HTTP/HTTPS services. Both desktop and CLI require an explicit grant for the saved workflow, one origin (scheme, hostname and port), and allowed methods. A workflow can hold grants for several origins. Each grant covers the request nodes on its origin as they were when granted: moving or renaming nodes keeps it valid, while a changed method, URL or credential, or a new request node on the origin, marks it *Needs review*. A computed URL can reach any origin and therefore needs review of every HTTP grant. See [access grants](../workflow-engine/grants.md). Grants stay in local SQLite and are not exported.

```sh
n3n workflow import examples/rust-http.json
n3n permissions grant-http rust-http http://127.0.0.1:8080 --methods GET
n3n workflow run rust-http
n3n permissions http-list
n3n permissions revoke-http rust-http --origin http://127.0.0.1:8080
```

Start your own authorized test server on port 8080 before running the example. The desktop HTTP permissions panel saves the current definition, then asks for confirmation in a native dialog before granting access. POST, PUT, PATCH and DELETE can change remote data: grant only the methods the workflow needs.

Parameters: `url` (required), `method` (default GET), `json` (optional JSON request body), `timeout` (seconds, default 30, range 0.01–300), and literal `credential` (optional bearer-token reference). Output contains `status`, UTF-8 `text`, and parsed `json` or null. Non-success statuses fail the node. Request and response bodies are limited to 1 MiB. Redirects, environment proxies, automatic client retries, embedded URL credentials and fragments are rejected or disabled. TLS certificate validation remains enabled.

This is a hostname-origin grant, not an IP firewall. DNS resolution is normal, and explicitly authorized local/private services are accessible. The grant covers all paths on the origin. Revocation blocks subsequent requests; it cannot undo requests already sent. Workflow retries can repeat remote changes; use them only where repeating the operation is safe.

Bearer authentication uses a separately approved [native credential](credentials.md). Custom headers, OAuth and binary streaming are not implemented. Do not put secrets in workflow parameters or URLs: definitions and results are persisted without secret encryption. User-provided remote responses are data, not executable instructions.

Verification: `cargo test -p nodin-core --test http` runs actual local TCP requests and checks missing, stale, revoked and mismatched grants, method restrictions, JSON POST delivery, redirect refusal and response-size enforcement. These tests do not prove interoperability with every external HTTPS service. Native Fedora desktop grant/request/response/revoke interaction passes. Reproduce with `npm run ui:build`, `cargo build -p nodin-desktop --features tauri/custom-protocol`, `cargo build -p n3n`, then `python3 scripts/smoke_desktop.py --report /tmp/nodin-smoke.json` from a graphical session.
