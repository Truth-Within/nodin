# Supply-chain controls (ADR-023)

These checks keep a dependency from changing, or arriving from an unexpected place, without a reviewed commit. They sit alongside the advisory audits in [security-audit.md](security-audit.md). Like those audits, they may not be weakened, skipped or narrowed to get a passing build.

| Control | Where | Command | Fails CI on |
|---|---|---|---|
| Pin check | `security-audit.yml`, job `supply-chain` | `python3 scripts/check_pins.py` | see below |
| Crate sources, licences, wildcards | `security-audit.yml`, job `supply-chain` | `cargo deny --locked check bans licenses sources` (cargo-deny 0.22.3, policy in [`deny.toml`](../../deny.toml)) | a crate from any registry other than crates.io or from git; a licence outside the allowlist; a wildcard version requirement |
| SBOM | `validate.yml`, every platform job | `cargo cyclonedx` 0.5.10 (CycloneDX 1.6, per workspace crate and target) and `npm sbom --sbom-format cyclonedx --omit dev` | an SBOM cannot be produced; the artifact `sbom-<target>` is uploaded on every build |
| Advisories | `security-audit.yml` (cargo-audit) and `validate.yml` (`npm audit`) | see [security-audit.md](security-audit.md) | vulnerabilities |
| Release provenance (SLSA-style attestations) | signing track (S) | not yet built | — |

## The pin check

`scripts/check_pins.py` (Python 3.11+, standard library only) fails when any of these is true:

- An npm dependency in `package.json` is not an exact `x.y.z` version: a range, a tag, a URL or a git reference.
- `package-lock.json` is not lockfile v3.
- The root entry of `package-lock.json` disagrees with `package.json`.
- A direct dependency resolves to a different version than the one pinned.
- An npm package resolves from anywhere other than `https://registry.npmjs.org/`.
- An npm package lacks a `sha512` integrity hash.
- `Cargo.lock` is missing.
- A crate in `Cargo.lock` comes from anything but crates.io, or lacks a checksum.
- A workflow `uses:` names a local path, a `docker://` image or anything not of the form `owner/repo@ref`.

Verified both ways on 2026-12-19:

- The current tree passes (104 npm packages).
- A copy with these changes fails with one message per problem:
  - `"vite": "^8.4.4"`;
  - one lockfile entry resolved from another host;
  - a `uses: ./local` step.

Evidence: [evidence/milestone-c-validation.txt](evidence/milestone-c-validation.txt).

## Licence policy

`deny.toml` lists exactly the licences that crates in `Cargo.lock` use today, with all features enabled:

- 0BSD
- Apache-2.0
- Apache-2.0 WITH LLVM-exception
- BSD-3-Clause
- CC0-1.0
- CDLA-Permissive-2.0
- ISC
- MIT
- MIT-0
- MPL-2.0
- Unicode-3.0
- Unlicense
- Zlib

cargo-deny warns about an allowance that no crate uses; when that happens, the entry is removed.

- **MPL-2.0** is file-level copyleft. It reaches the desktop unmodified through Tauri's HTML parsing (`cssparser`, `cssparser-macros`, `selectors`, `dtoa-short`) and through `dirs` (`option-ext`). It is listed in `THIRD-PARTY-NOTICES.txt`. On the npm side, MPL-2.0 appears only in `lightningcss`, which is build tooling and not bundled.
- **Copyleft beyond MPL-2.0** (GPL, LGPL-only, AGPL, SSPL and similar) needs the owner's approval before it is added. Crates offering LGPL only as one alternative in an `OR` expression are fine.
- **The workspace crates** are `publish = false` and `LicenseRef-Proprietary`, so cargo-deny's private-crate rule skips them. The SDK's licence is ADR-022, still open as an owner decision.

Verified negative case: removing `MPL-2.0` from the allowlist makes `cargo deny check licenses` fail with `rejected: license is not explicitly allowed` for each MPL crate.

## Changing a dependency

1. Pin it exactly (`npm install --save-exact`; Cargo requirements without `*`).
2. Run these locally:
   ```sh
   python3 scripts/check_pins.py
   cargo deny check bans licenses sources
   cargo audit
   npm audit --audit-level=high
   python3 scripts/dependency_inventory.py
   ```
   The last one regenerates `docs/development/dependency-inventory.json`.
3. If the dependency introduces a new licence, add the licence to `deny.toml` in the same pull request, with a one-line reason, and update `THIRD-PARTY-NOTICES.txt`.
