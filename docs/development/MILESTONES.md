# Development record

## Repository bootstrap
- Private Truth-Within/nodin created in the authenticated account.
- SSH authenticated as Truth-Within.
- Initial main commit f29a561 pushed successfully.
- Naming, licensing decision and environment preflight recorded.

## Local automation vertical slice
- Branch: feature/local-automation-core.
- Original Python engine, local API and n3n CLI; Electron desktop and interactive graph editor.
- 24 automated tests passed, including actual file writes, organizer moves, local HTTP, FFmpeg encoding, permission denial, retry recovery, CLI restart persistence and independent background schedules.
- Desktop launched on Fedora and reported 3 loaded nodes, 22 library entries and no renderer toast errors.
- Tests: docs/development/evidence/engine-tests.txt.
- Packaging and deeper UI interaction validation are in progress.
- This milestone does not establish Windows support or production readiness.

## Rust-first migration
- User directive supersedes the Python/Electron architecture; archived prototype commit 57fb7c1 pushed successfully.
- Shared Rust engine, Clap native CLI, Tokio scheduler, SQLite and Tauri/React/TypeScript desktop implemented.
- Seven native tests pass. Rust Clippy passes with warnings denied. TypeScript/Vite build passes.
- Native Fedora Tauri window loaded a CLI-created graph, executed it through the UI and persisted a successful result visible to the CLI. Evidence: tauri-runtime.json.
- Four-target GitHub Actions configuration added; remote runtime/build results pending.
- This migration has fewer integrations than the archived prototype; the status matrix explicitly tracks that gap.

## Native execution controls
- Separate feature branch `feature/native-execution-controls`.
- Explicit approval resumption from immutable workflow/input snapshot, durable approval trace, atomic multi-client claim.
- Graceful detached service stop and schedule removal.
- Workflow/node metadata and editor timeout/retry preservation.
- Follow-up validation is recorded in rust-controls-tests.txt and tauri-controls-runtime.json, separately from the initial seven-test milestone.
- Baseline native package smoke checks are in packaged-launch.json; they prove processes started, not full installer interaction.

- Control follow-up evidence: 13 native tests pass; native desktop approval/metadata smoke passes. Baseline commit 3c695c8 passed all four hosted platforms; release-archive follow-up 37d7f4d is being checked separately.
