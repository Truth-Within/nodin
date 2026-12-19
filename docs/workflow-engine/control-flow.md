# Control flow, errors and waits

Milestone D added these node types. Existing types keep their behaviour (`logic.if` is still `@1` unless you choose `logic.if@2`). The generated [node reference](node-reference.md) lists their parameters.

## Conditions: `logic.if@2`

Parameters are a condition group: `{"combinator": "and" | "or", "conditions": [...]}`. Each condition is one of:

- `{"left": …, "operator": "gt", "right": …}`. Operators:
  - `equals`, `notEquals`, `gt`, `gte`, `lt`, `lte`;
  - `contains`, `notContains`, `startsWith`, `endsWith`, `in`;
  - `isEmpty`, `isNotEmpty`, `exists`, `isTrue`, `isFalse`.
- `{"expression": "{{ … }}"}`, which is true when the value is truthy.
- A nested group. Groups nest at most 4 levels, with at most 32 conditions per group.

Unknown operators are refused when the workflow is saved. Comparing values of different types with `gt`/`lt` is a permanent error.

Outputs:
- `true` or `false` receive the **input**.
- `out` receives `{condition, port, value}`.

`logic.if@1` keeps its old behaviour: the whole `{condition, value}` object goes down the matching branch.

## Switch: `logic.switch@1`

`{"value": …, "cases": [{"port": "invoice", "equals": "invoice"}, {"port": "big", "condition": {…}}], "fallback": "default"}`

The first matching case receives the input; if no case matches, the fallback output receives it. Each case port is an output on the canvas. Case names:
- use letters, digits, `_` or `-` (at most 40);
- are distinct;
- may not be `out`, `error` or the fallback name.

`out` receives `{port, value, matched}`.

## Merge: `flow.merge@1`

Combines the inputs that carry data. Branches that were not taken are left out.

| Mode | Output |
|---|---|
| `append` | One list: arrays are concatenated, other values appended (at most 10,000) |
| `waitAll` | An object keyed by the node each input came from |
| `first` | The first live input, in connection order |
| `byKey` | Lists of objects joined on `key`, in first-seen order |

## Loops: `flow.loop@1`

`{"items": "{{input.items}}", "maxIterations": 1000}`

- The **body** is every node reachable from the loop's `body` output. Body nodes may only be reached from the loop or from other body nodes, which validation checks. Connect follow-up work to `done`.
- Each item runs the body once, in order. Inside the body, `item`, `index` and `loop` are available, and the node fed by `body` receives the item as its input.
- **`done`** receives the list of iteration results. An iteration's result is the output of its last body node, or an object keyed by node when the body has several ends.
- **Limits:**
  - `maxIterations` defaults to 1,000, with a maximum of 10,000; more items is a permanent error;
  - the results kept in the run record may total at most 16 MiB.
- **Records:** finished iterations are kept in the loop's run record. The iteration in progress has its own node records (`nodes.<loop>.frame`).
- **Resume:** a resumed run continues at the iteration that stopped, and completed steps of that iteration are not repeated. Approvals inside a loop are asked once per iteration (scope `loop[i]/`).

## Sub-workflows: `flow.subworkflow@1`

`{"workflow": "child-id", "version": 3, "input": …}`

- The child runs inside the parent run. Its node records are under `nodes.<id>.child`, with its own type pins.
- **Version:** the version is recorded the first time the node runs (the latest version when `version` is empty), so a resumed run keeps using the same version.
- **Recursion:** recursion is refused, and nesting is limited to 8 levels.
- **Grants:** the child runs with **its own grants**. Folder, HTTP and credential grants of the parent are not passed on, so calling a workflow never widens what either workflow may do. Grant the child separately.

## Variables: `data.setVariable@1`

`{"name": "total", "value": "{{ sum(input) }}"}` stores a value for later nodes of the run (`{{vars.total}}`) and outputs it.

- Names start with a letter or `_`, use letters, digits or `_`, and have at most 64 characters.
- A run holds at most 256 variables.
- A sub-workflow has its own variables.

## Error outputs

Every node has an `error` output.

**When `error` is connected and the node fails** (after its retries):
- the node is recorded as `failed` with `handled: true`;
- the `error` output receives `{error, node, retryable}`;
- the node's other outputs are skipped, and the run continues.

**Without an `error` connection,** a failure fails the run as before.

## Retry classification

- **Permanent errors are never retried,** even when a node has several attempts. They include:
  - invalid parameters;
  - expression errors;
  - type errors;
  - missing grants;
  - file errors other than an interrupted or timed-out operation;
  - HTTP responses other than 408, 429 and 5xx;
  - outputs over 4 MiB;
  - loop and sub-workflow configuration errors;
  - `flow.fail` with `retryable: false`.
- **Other errors are retryable:** network errors, HTTP 408, 429 and 5xx, timeouts, and `flow.fail` by default.

The run record stores `retryable` on failed nodes.

## Node timeouts

A node's optional `timeout` (0.01–86,400 seconds) limits each attempt. A timeout is a retryable error and follows the `error` output when one is connected. The workflow deadline (`settings.timeout`) still applies to the whole run.

## Workflow error handler

`settings.errorWorkflow: "handler-id"` starts that workflow once when a run fails or times out. Its input is:

```
{run: {id, workflow, status, error}, failedNode}
```

- The failed run records `errorHandler: {workflow, run, status}`, and the handler run records `errorHandlerFor`.
- Handler runs never start handlers.
- A workflow cannot name itself as its own handler.

## Durable waits: `flow.wait@1`

ADR-010 sets the ownership: D owns the semantics and state, H1 the timer service, and E the event sources.

`{"mode": "time", "seconds": 3600}` (or `until`, in Unix seconds), or `{"mode": "event", "event": "invoice.paid"}`.

**When a run reaches a wait:**
- The run is saved with status `waiting_timer` or `waiting_event`.
- `wait` holds `{id, mode, node, dueAt | event}` and a SHA-256 hash of a single-use token.
- The token itself (32 random bytes, hex) is returned once, as `waitToken`, to the caller that started or resumed the run. It is never stored.

**A wait survives restarts and is resumed explicitly:**

| How | Command |
|---|---|
| By id | `n3n runs resume-wait RUN WAIT_ID [--payload JSON] [--early]`, or **Resume wait** in the desktop inspector. A timer wait that is not yet due needs `--early` (the desktop says it resumes early). |
| By token (event waits) | `echo TOKEN \| n3n runs resume-token [--payload JSON]`. The token is read from standard input so it stays out of the process list and shell history. |

**After resuming:**
- The payload becomes the wait node's output. Without a payload, a timer passes its input on and an event gives `null`.
- Each wait resumes once. History is kept in `waits`.
- Waiting runs can be cancelled.
- Reviewed recovery (`n3n runs resume`) cannot skip a wait.
- Until H1 adds the timer service, waits do not resume by themselves. `flow.delay` remains the automatic in-run delay.
