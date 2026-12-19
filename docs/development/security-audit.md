# Dependency security audits

nodin audits both dependency ecosystems in GitHub Actions. Neither audit may be weakened, skipped or narrowed just to get a passing build.

| Ecosystem | Where | Command | Fails CI on |
|---|---|---|---|
| npm (frontend build tooling) | `validate.yml`, every platform job | `npm audit --audit-level=high` | high or critical advisories |
| Rust (`Cargo.lock`) | `security-audit.yml`, job `cargo-audit` | `cargo audit --file Cargo.lock` | any RustSec **vulnerability** (cargo-audit exit status) |

## cargo audit

- **Workflow:** `.github/workflows/security-audit.yml`. It runs on pushes to `main`, `feature/**` and `fix/**`, on pull requests, weekly (Monday 04:17 UTC) and on manual dispatch. The weekly run catches advisories published after the last change. `Cargo.lock` is platform-independent, so a single Ubuntu job scans the whole workspace, including the Windows, macOS and desktop dependencies.
- **Tool:** cargo-audit is pinned to `0.23.0` and installed with `cargo install --locked`. The RustSec advisory database is fetched fresh on every run.
- **Configuration:** `.cargo/audit.toml`
  - `advisories.ignore = []`: no advisory is ignored.
  - `informational_warnings = ["unmaintained", "unsound", "notice"]`: these advisories are printed with their dependency trees but do not fail the job.
  - `output.deny = []`: warnings are not promoted to failures. Vulnerabilities fail regardless of this setting.
  - `yanked.enabled = true`: yanked versions are reported as warnings.
- **Visibility:** the full output, including warnings and dependency trees, is in the job log. A condensed copy is written to the run's step summary.
- **Verified behaviour (2026-12-19):** the current `Cargo.lock` exits 0 with 6 warnings. The pre-remediation lockfile from Codex head `86a57f7` exits 1 with 6 vulnerabilities (cookie, libsqlite3-sys, serde_json ×3, url).

Run it locally:

```sh
cargo install cargo-audit --locked --version 0.23.0
cargo audit
```

## Handling a failure

1. **Prefer an upgrade.** Try `cargo update -p <crate>` for a semver-compatible fix, or raise the requirement in the owning `Cargo.toml`. Then run the full test suite and the desktop smoke test.
2. **If no fix exists**, assess whether the vulnerable code path is reachable from nodin. Any exception must be added to `advisories.ignore` together with:
   - the advisory ID
   - why it is not exploitable in nodin, or why it is accepted
   - who reviewed it and when
   - a re-review date

   Record all of this in the table below, in the same pull request. An ignore entry without such a record is not allowed.

### Accepted exceptions

None.

## Current informational warnings (2026-12-19, Milestone B.1)

These are warnings, not vulnerabilities. They remain visible in every run. Each has a review date; at that date the entry is resolved or its rationale is renewed with a new date.

| Crate | Advisory | Kind | Reaches nodin through | Rationale | Review by |
|---|---|---|---|---|---|
| zbus_names 3.0.0, zvariant 4.2.0, zvariant_derive 4.2.0 | RUSTSEC-2026-0371 / 0370 / 0372 | unmaintained | keyring 3.6.3 → secret-service 4 → zbus 4 (Linux Secret Service credential backend, used at runtime) | No known vulnerability. keyring 4.x uses separately packaged stores with newer zbus; that API migration of `credentials.rs` is planned in Milestone J1 (ADR-008). | 2027-03-19 |

Resolved in B.1: moving to Tauri 2.13 (needed by `tauri-plugin-dialog` for native confirmations) upgraded glib from 0.18 to 0.22 (RUSTSEC-2024-0429) and removed proc-macro-error (RUSTSEC-2024-0370) and chrono (RUSTSEC-2026-0543) from `Cargo.lock`. `cargo audit` now exits 0 with 3 warnings.

## Related supply-chain checks

Pin checks, crate source and licence policy (`cargo deny`) and per-build CycloneDX SBOMs are described in [supply-chain.md](supply-chain.md). cargo-deny is not used for advisories, so `.cargo/audit.toml` remains the only place an advisory exception could be recorded.
