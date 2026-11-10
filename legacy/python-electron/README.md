# Superseded Python/Electron prototype

This preserves the tested 0.1 development milestone and is not the selected nodin architecture. The required product is now Rust/Tokio/Clap and Tauri/React/TypeScript in `crates/` and `apps/nodin/`.

Historical evidence under `docs/development/evidence/engine-tests.txt`, `desktop-launch.*`, `native-packages.txt` and `linux-build.txt` describes this prototype, not the Rust implementation. Source paths and package manifests were reorganized during migration; use commit 57fb7c1 for a reproducible historical checkout. Do not use this directory as a second active engine or ship its installers as the Rust product.
