# nodin
**The Knot Tied Inside.**

nodin is the independent local-first automation product of **NodusWithin**. Its CLI is **n3n**. This is a functional development preview, not a completed production platform or an n8n affiliate.

## Run from source
Requires Python 3.12+ with a compatible cryptography wheel, Node.js/npm, and desktop libraries required by Electron.
```sh
python3 -m venv .venv
.venv/bin/pip install -r requirements-build.txt
npm ci
./n3n up --detach
./n3n workflow import examples/hello.json
./n3n workflow run hello --wait
./n3n dev
```
On Windows use `.venv\Scripts\python.exe n3n.py` instead of `./n3n`. Windows has not yet been runtime-verified.

The desktop opens a real application window; it does not require a browser. Both interfaces use the same authenticated local engine and SQLite state. The engine remains running when the window closes. Stop explicitly with `n3n engine stop`. Development builds store data in `~/.nodin`; set `NODIN_HOME` to isolate a test instance.

## Current implementation
Editable graph canvas, connections, zoom/pan, minimap, node search/configuration, themes, undo/redo, versions, JSON import/export, execution history, branches, bounded data mapping, retry, cancellation, approval checkpoints, interval schedules, file operations, HTTP, trusted executable/FFmpeg integration, an OpenAI-compatible HTTP adapter, and declarative data plugins. API, CLI, and integration tests exercise real local operations.

Capabilities are denied until separately granted. Editing nodes, connections or variables revokes existing grants. Imported workflow permissions do not authorize operations. Executable grants permit trusted host code, **not sandboxed untrusted code**. The encrypted credential fallback stores its key in a protected local file; it does not protect against compromise of the signed-in account.

## Verify
```sh
.venv/bin/python -m unittest discover -s tests -v
node --check apps/desktop/main.cjs
node --check apps/desktop/renderer.js
```
Tests require permission to open localhost sockets. See `docs/development/evidence` for actual results.

## Scope
This preview does not implement the full requested platform. Distributed workers, hardware/GUI automation, broad cloud connectors, autonomous multi-agent tools, subworkflows, full expression evaluation and untrusted executable plugin isolation remain outstanding. The AI adapter requires a user-configured provider and has not been live-tested with a model. No paid provider is required for core offline workflows.

No n8n code or assets are included. The private repository is https://github.com/Truth-Within/nodin. No ownership of nodin.dev or public package namespace is claimed.
