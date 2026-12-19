# WASM runtime spike: decision record

Status: **decided**, 2026-12-19 (Milestone C). Implements the C deliverable "a WASM runtime spike, delivered as a decision record only" for register entry ADR-002 ([ARCHITECTURE_DECISION_REGISTER.md](../roadmap/ARCHITECTURE_DECISION_REGISTER.md#adr-002-third-party-code-runtime)). No runtime code was added to the workspace. The WASM code node and the plugin runtime are built in Milestone I.

> Numbering note: the files `ADR-001.md` and `ADR-002.md` in this folder are the original Rust-first decisions. The ADR numbers in this record refer to the roadmap register.

## Question

Can an embedded WebAssembly runtime give nodin what [TARGET_ARCHITECTURE.md §6](../roadmap/TARGET_ARCHITECTURE.md#6-code-execution-sandbox) requires of third-party code? That means:

- deterministic CPU limits;
- a wall-clock limit;
- a memory cap;
- no ambient authority (nothing the engine did not hand in);
- a cost low enough to run per node.

It must do this inside the shared Rust core (constraint 10), without unrestricted code execution in the core or the webview (constraint 7).

## What was measured

A throwaway crate in a scratch directory, outside the repository. Setup:

- `wasmtime = "51.0.2"` with `default-features = false` and the features `cranelift`, `runtime`, `wat` and `std`;
- one `Engine` with `consume_fuel(true)` and `epoch_interruption(true)`;
- a `Store` per call, with `StoreLimitsBuilder` (memory cap, 1 instance, 4 tables);
- an **empty `Linker`**, so the host provides no functions at all.

Machine: the Linux x86-64 development container, 4 CPUs. Raw output: [`evidence/wasm-runtime-spike.txt`](../development/evidence/wasm-runtime-spike.txt).

| # | Probe | Result |
|---|---|---|
| 1 | Guest `loop br` forever, fuel 50,000,000 | Trapped `OutOfFuel` after 23–31 ms (two runs) |
| 2 | Same loop, unlimited fuel; another thread bumps the epoch after 100 ms | Trapped `Interrupt` at 100.5 ms |
| 3 | `memory.grow` by 100 pages with a 256 KiB store limit | Returned `-1` (refused); the host is unaffected |
| 3b | Module declaring a 4 MiB initial memory under a 256 KiB limit | Instantiation refused: "memory minimum size of 64 pages exceeds memory limits" |
| 4 | Module importing `wasi_snapshot_preview1::fd_write` | Link refused: "unknown import … has not been defined". With no WASI linked, the guest has no files, sockets, clock, environment or randomness |
| 5 | Byte transform through linear memory (JSON in, JSON out) | Instantiation 21–33 µs; 10,000 calls (write input, call, read output) in 0.93–1.02 ms |
| — | Module compile (WAT → native code, tiny module) | 2 ms |
| — | Binary size, release and stripped | 12.9 MB with wasmtime, against a 0.36 MB baseline: about **+12.5 MB** |
| — | Clean release build of the crate and its 110 dependencies | 194 s on 4 CPUs |
| — | `cargo deny check licenses sources` with nodin's [`deny.toml`](../../deny.toml); `cargo audit` | Both pass. wasmtime is `Apache-2.0 WITH LLVM-exception`, already allowed. No advisories |

## Decision

1. **Adopt wasmtime as the default third-party code runtime**, as ADR-002 option (e) recommends. The spike showed every required guarantee with the stock API:
   - **fuel** gives deterministic CPU accounting, reproducible across machines;
   - **epochs** give the wall-clock limit;
   - **`StoreLimits`** gives the memory cap;
   - **the linker** gives capability-only access.
2. **Host interface: explicit host functions only, no WASI preview 1.** The engine links exactly the functions a node's granted capabilities allow. For example, a `net.http` import exists only when the node's grant covers it, and it routes through the existing HTTP grant enforcement. If WASI is used at all, it is the component model (WASI preview 2) with no preopened directories and no inherited environment.
3. **One `Store` per node execution**, built from per-node limits:
   - default fuel budget of 1,000,000,000;
   - default memory cap of 64 MiB;
   - wall clock equal to the node's timeout, enforced by an epoch ticker owned by the engine.
   The existing run cancellation bumps the epoch. Compiled `Module`s are cached by content hash, the same SHA-256 used for plugin signing (ADR-015).
4. **Data in and out as bytes of canonical JSON.** The guest exports an allocator and a `run(ptr, len) -> (ptr, len)` entry point. The output is parsed and checked against the node's output schema (registry, ADR-001) before it reaches the next node.
5. **Feature-gated in the core.** The runtime lives in `nodin-core` behind a `wasm` Cargo feature, enabled for `n3n` and the desktop. A build without it keeps the current behaviour. The +12.5 MB is accepted for the desktop and CLI, and is reported in release notes.
6. **Packaging:** a WASM module is a plugin package artifact, covered by the existing ed25519 signature over the manifest. The manifest records the module's content hash, and the engine refuses to load a module whose hash differs. Trust and revocation checks (`trust::ensure_usable`) apply unchanged.
7. **Not chosen:**
   - an embedded JavaScript engine (option b): it would put a dynamic code interpreter in the core process with a much larger attack surface;
   - wasmer and wasmi:
     - wasmi is an interpreter: smaller, but 10–100× slower;
     - wasmer offers no capability or limit model that wasmtime lacks, and wasmtime has the Bytecode Alliance security process and regular CVE handling.
   Process isolation (option d) stays the escape hatch for Python, shell and CLI tools, behind its own grant (Milestone I).

## Risks and follow-ups for Milestone I

- **Sandbox escape** through a wasmtime bug is the main residual risk. Mitigations:
  - pin wasmtime and track it with `cargo audit` and `cargo deny`;
  - fuzz every host function;
  - keep a hostile-module test suite: infinite loops, memory bombs, deep recursion, oversized tables, import probing.
- **Compile cost** grows with module size. Cranelift compile time for large modules must be measured in I. Precompiled modules (`Module::serialize`) are only loaded when produced locally by the same wasmtime version, never from a package.
- **Build time and size:** about +3 minutes on a clean CI build per target. CI caching (`Swatinem/rust-cache`) absorbs it after the first run.
- **Licence:** no new licence enters the allowlist. The SDK that guest authors compile against is still subject to ADR-022, the owner's licensing decision, which remains open. Nothing is published until the owner decides.
