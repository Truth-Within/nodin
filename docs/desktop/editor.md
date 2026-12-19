# Rust desktop editor

This guide covers the active Tauri/React editor (`apps/nodin`). The older
[desktop guide](README.md) describes the archived Python/Electron prototype.
The Rust engine stays authoritative: the editor sends definitions to it for
validation, saving and execution and never re-implements those rules.

## Layout

- **Toolbar**: workflow name, an *Unsaved changes* indicator, New, Validate,
  Save, Run workflow, Delete and Theme.
- **Left panel**: open a saved workflow, search and add nodes (click or drag),
  manage declarative plugins. Each installed integration shows its trust state
  (signed by a trusted publisher, local unsigned, revoked or publisher no longer
  trusted); removing one asks for native confirmation.
- **Canvas**: React Flow graph. Drag nodes, click an output handle and then an
  input handle to connect them. Select a node or connection and press
  Backspace to remove it.
- **Right panel** has three tabs (arrow keys move between them):
  - **Editor**: workflow settings and the selected node's form, retry policy
    and Advanced JSON.
  - **Executions**: run history, read-only run details and run controls.
  - **Access**: credentials, HTTP permissions and folder permissions.

On narrow windows the panels stack vertically above and below the canvas.

## Conditional branches

`logic.if` nodes show three labelled outputs: **true**, **false** and
**always**. Connections remember which output they leave from and are saved as
the engine's `true`, `false` or `out` port. At run time the engine follows the
branch matching the condition and marks the other branch *skipped*. Other node
types have a single main output (plus **on error**, see below). Port rules
are validated by the engine: only `logic.if` may use `true`/`false`.

## Control flow (Milestone D)

Every node has an orange **on error** output. Connecting it handles that node's
failures, and the run continues. A **switch** shows one output per case plus
its fallback; renaming a case renames its output. A **loop** has **each item**
(the loop body) and **done** outputs. Forms cover the condition builder of
`logic.if@2` (operators and nested and/or groups), switch cases, loops, merge
modes, sub-workflows (chosen from saved workflows), waits and variables. Each
node has a **Node timeout** and an **Expression preview**: the preview is
evaluated by the Rust engine, using the workflow's language, without side
effects. **Workflow settings** choose the expression language (new workflows
start with 2), strict expressions and an error workflow. Waiting runs show what
they wait for in the execution inspector, and **Resume wait** continues them
with an optional JSON payload. A timer that is not yet due is resumed only
after the dialog says it resumes early. See
[control flow](../workflow-engine/control-flow.md) and
[expressions](../workflow-engine/expressions.md).

## Node forms and Advanced JSON

Typed forms exist for `trigger.manual`, `data.identity`, `flow.approval`,
`data.set`, `data.map`, `logic.if`, `flow.delay`, `flow.fail`, the `file.*`
nodes and `http.request`. Values typed as **JSON** in a value field are parsed;
invalid JSON is explained inline and the previous value is kept. Forms keep
parameter keys they do not know about.

Node types without a hand-written form (for example plugin nodes and new
registry types) get a **form generated from the node type's parameter schema**
in the registry: enum values become a select, strings, numbers and integers get
typed fields, and anything else is a JSON value field. Schema rules are enforced
by the engine when you validate or save, not by the form
([node registry](../workflow-engine/node-registry.md)).

**Advanced JSON** remains available for every node, including plugin nodes and
unknown types. *Apply parameters* replaces the node's parameters only when the
text is valid JSON; otherwise the error is shown and nothing changes.

**Retry policy** sets attempts (1–10) and backoff seconds (0–60).
**Workflow settings** sets the workflow timeout (0.01–86400 seconds; the engine
default is 3600). Out-of-range values are rejected by the engine when you
validate or save, and the engine's message is shown.

## Saving, validation and unsaved changes

- **Validate** asks the engine to check the current definition without saving.
- **Save** validates first. If the engine rejects the definition, its message
  appears in a banner under the toolbar, the status bar says *Not saved*, and
  nothing is written. Run workflow saves (and so validates) before running.
- The editor compares the current definition with the last loaded or saved one.
  When they differ the toolbar shows *Unsaved changes*, and **New** or opening
  another workflow asks before discarding edits (*Keep editing* or
  *Discard changes*). Viewing executions never marks the workflow as changed.
- Closing the window (or quitting) while there are unsaved edits, or while an
  execution started in this window is still running, asks first in a native
  dialog. Declining keeps the window open.
- Deleting nodes that have connections (Backspace or Delete) asks first.
  Confirmation dialogs keep keyboard focus inside them, cancel on Escape and
  return focus to where it was.

## Executions

The **Executions** tab lists up to the 100 most recent runs (newest first) with
status, workflow name and start time. *This workflow only* filters the list.

Selecting a run shows its stored record: start and finish time, duration, any
waiting approval node, recovery count, the run error, and one row per node of
the workflow snapshot the run used, with status, attempts, error and output.
If the run belongs to the workflow being edited, canvas nodes are coloured by
their status (succeeded, failed, running, waiting, skipped). This view is
read-only: it fetches the record again when history refreshes and never
changes the workflow, its versions or its unsaved state.

For the selected run you can **Approve**, **Cancel**, or **Review and resume**
when the engine allows it (see [execution recovery](../workflow-engine/recovery.md)).
The existing per-run Approve and resume, Cancel and Resume buttons above the
list remain available.

While any execution is running or waiting, the list and the selected run
refresh every second, so approvals, cancellations and completions made from
the CLI appear without pressing Refresh. Runs started elsewhere appear after
**Refresh** or the next automatic refresh.

## Deleting a workflow

**Delete** opens a native system confirmation explaining what is removed.
Declining keeps the workflow. On confirmation the engine deletes the workflow in one transaction and the status bar reports how
many versions and grants were removed and how many executions were kept. See
the [deletion policy](../workflow-engine/deletion-policy.md).

## Permissions

The folder, HTTP and credential panels list each grant of the workflow with its
state: *Active*, or *Needs review* when the nodes that use it changed what they
access. Granting saves the workflow first and then asks in a native dialog owned
by the Rust side; folders are chosen in the system folder picker. See
[access grants](../workflow-engine/grants.md).

## IPC boundary (Milestone C)

The webview has no generic engine bridge. Every operation is its own Tauri
command (`workflow_save`, `run_approve`, `grants_list`, `plugin_install`, ...),
and anything that grants access or deletes data is a Rust-owned command that
asks for native confirmation first. The desktop smoke suite checks that the
removed `engine_call` bridge and the old grant and delete entry points are
unreachable from the webview, and that sensitive commands do nothing when the
confirmation is not given (ADR-006).
