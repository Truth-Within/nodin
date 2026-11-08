# NodusWithin engineering preflight

Date: 2026-11-08 (Africa/Kampala)

Product: nodin. CLI: n3n. Tagline: The Knot Tied Inside.
Required private repository: https://github.com/Truth-Within/nodin
No affiliation with n8n. No domain ownership or package-name ownership claimed.

## Verified environment

- Linux x86_64 workspace contains the unrelated Look Through Studio project; preserve it.
- Git 2.56.0 is available. Current workspace is not a Git repository.
- GitHub CLI is unavailable. No GH_TOKEN or GITHUB_TOKEN environment authentication is present.
- GitHub public API confirms account Truth-Within exists.
- Unauthenticated repository API returns 404. This does NOT distinguish a private repository from a nonexistent repository.
- SSH authentication failed: the SSH agent refused signing; GitHub returned permission denied. No key contents were read.
- GitHub integration was offered; connection is not yet confirmed.
- Node 24.22.1 is available in the adjacent REA installation. Rust/Cargo are not on PATH. WebKitGTK 4.1 development metadata is unavailable. RPM build tools and dpkg-deb are available. Windows runtime is unavailable.

## Mandatory gate

The owner's directive requires authenticated repository inspection/creation and an initial push before substantial implementation. This gate is pending secure GitHub authorization. No repository was created, no remote was modified, and no application implementation or installer is claimed.

After authorization: inspect the existing repository if present; otherwise create it private under Truth-Within. Confirm main, preserve existing contents, commit the baseline, push and verify the remote commit. Do not create it under another account. Use feature branches and tested pull requests for substantial changes.

## Initial reference findings — incomplete investigation

Sources inspected:

- https://github.com/n8n-io/n8n/blob/master/LICENSE.md
- https://docs.n8n.io/hosting/scaling/queue-mode/
- https://docs.n8n.io/data/data-structure/
- https://docs.n8n.io/integrations/creating-nodes/overview/
- https://v2.tauri.app/security/
- https://www.electronjs.org/docs/latest/tutorial/security

n8n's license distinguishes Sustainable Use License code, separately licensed enterprise files, and third-party components. The default project decision is independent implementation, with no n8n code or assets incorporated. This is a project reuse policy, not a completed legal review.

n8n passes arrays of items between nodes, with JSON and binary representations. Its queue mode separates the main process handling timers/webhooks from workers: Redis carries execution identifiers, workers retrieve workflow information and persist results in a database, and completion is signaled back. These illustrate useful separation of scheduling, durable state and execution. They do not require nodin to adopt Redis for a single-machine installation.

Initial nodin design candidates: a shared engine and persistence contract for desktop and CLI; durable execution records; explicit node input/output contracts; bounded concurrency; artifact references for large media; explicit capability grants; and a separate opt-in background process. These are proposed, not implemented.

Tauri remains a candidate subject to installing Rust and Linux WebKitGTK development prerequisites and validating packaging. Electron is an alternative with bundled browser/runtime costs. An Electron implementation would require renderer isolation, disabled Node integration in renderers, restricted IPC, and untrusted-navigation controls. No framework decision or executable validation is complete.

## First implementation milestone after repository setup

Build and test one integrated path: desktop graph editing → validated workflow → real local integration execution → persisted result → independent n3n inspection. Record exact tests, commits, pushes, limitations and packaging evidence. Expand only from that functioning foundation.

All application acceptance criteria remain unimplemented. Deep n8n implementation analysis, dependency inventory, packaging and Windows verification remain outstanding. No source publication license has been selected on the owner's behalf.
