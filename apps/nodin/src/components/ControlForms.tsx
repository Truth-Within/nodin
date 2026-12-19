// Forms for the Milestone D control-flow nodes. Like the other forms they
// only shape parameters; the engine validates conditions, case names,
// limits and expressions when the workflow is saved and when it runs.
import { useState } from "react";
import { rpc } from "../api";
import {
  Hint,
  NumberField,
  SelectField,
  TextField,
  ValueField,
} from "./fields";

type Params = Record<string, unknown>;
type Change = (next: Params) => void;

/** Condition operators, in the engine's order (control::OPERATORS). */
export const OPERATORS: { value: string; label: string; unary?: boolean }[] = [
  { value: "equals", label: "equals" },
  { value: "notEquals", label: "does not equal" },
  { value: "gt", label: ">" },
  { value: "gte", label: "≥" },
  { value: "lt", label: "<" },
  { value: "lte", label: "≤" },
  { value: "contains", label: "contains" },
  { value: "notContains", label: "does not contain" },
  { value: "startsWith", label: "starts with" },
  { value: "endsWith", label: "ends with" },
  { value: "in", label: "is one of" },
  { value: "isEmpty", label: "is empty", unary: true },
  { value: "isNotEmpty", label: "is not empty", unary: true },
  { value: "exists", label: "exists", unary: true },
  { value: "isTrue", label: "is true", unary: true },
  { value: "isFalse", label: "is false", unary: true },
];
const MAX_DEPTH = 4;
const MAX_CONDITIONS = 32;

const obj = (v: unknown): Params =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Params) : {};
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

function with_(p: Params, key: string, value: unknown): Params {
  const next = { ...p };
  if (value === undefined) delete next[key];
  else next[key] = value;
  return next;
}

/** One condition: left, operator, right; or an expression; or a group. */
function ConditionRow(props: {
  value: Params;
  depth: number;
  index: number;
  onChange: Change;
  onRemove: () => void;
}) {
  const c = props.value;
  if ("conditions" in c)
    return (
      <fieldset className="condition-group">
        <legend>Group {props.index + 1}</legend>
        <ConditionGroup
          value={c}
          depth={props.depth + 1}
          onChange={props.onChange}
        />
        <button type="button" onClick={props.onRemove}>
          Remove group
        </button>
      </fieldset>
    );
  if ("expression" in c)
    return (
      <fieldset className="condition">
        <legend>Condition {props.index + 1}</legend>
        <ValueField
          label="Expression (true when truthy)"
          value={c.expression}
          onChange={(v) => props.onChange({ expression: v })}
        />
        <button type="button" onClick={props.onRemove}>
          Remove condition
        </button>
      </fieldset>
    );
  const op = typeof c.operator === "string" ? c.operator : "equals";
  const unary = OPERATORS.find((o) => o.value === op)?.unary;
  return (
    <fieldset className="condition">
      <legend>Condition {props.index + 1}</legend>
      <ValueField
        label="Value"
        value={c.left}
        onChange={(v) => props.onChange(with_(c, "left", v))}
      />
      <SelectField
        label="Operator"
        value={op}
        options={
          OPERATORS.some((o) => o.value === op)
            ? OPERATORS
            : [...OPERATORS, { value: op, label: `${op} (unknown)` }]
        }
        onChange={(v) => {
          const next = with_(c, "operator", v);
          if (OPERATORS.find((o) => o.value === v)?.unary) delete next.right;
          props.onChange(next);
        }}
      />
      {!unary && (
        <ValueField
          label="Compared with"
          value={c.right}
          onChange={(v) => props.onChange(with_(c, "right", v))}
        />
      )}
      <button type="button" onClick={props.onRemove}>
        Remove condition
      </button>
    </fieldset>
  );
}

/** A group of conditions combined with and/or; groups nest up to 4 levels. */
export function ConditionGroup(props: {
  value: Params;
  depth?: number;
  onChange: Change;
}) {
  const g = props.value;
  const depth = props.depth ?? 0;
  const items = list(g.conditions);
  const set = (next: unknown[]) => props.onChange({ ...g, conditions: next });
  const full = items.length >= MAX_CONDITIONS;
  return (
    <div className="condition-builder" data-depth={depth}>
      <SelectField
        label="Match"
        value={g.combinator === "or" ? "or" : "and"}
        options={[
          { value: "and", label: "All conditions (and)" },
          { value: "or", label: "Any condition (or)" },
        ]}
        onChange={(v) => props.onChange({ ...g, combinator: v })}
      />
      {items.map((c, i) => (
        <ConditionRow
          key={i}
          index={i}
          depth={depth}
          value={obj(c)}
          onChange={(next) => set(items.map((x, j) => (j === i ? next : x)))}
          onRemove={() => set(items.filter((_, j) => j !== i))}
        />
      ))}
      <div className="row-actions">
        <button
          type="button"
          disabled={full}
          onClick={() =>
            set([...items, { left: "", operator: "equals", right: "" }])
          }
        >
          Add condition
        </button>
        <button
          type="button"
          disabled={full}
          onClick={() => set([...items, { expression: "{{ true }}" }])}
        >
          Add expression
        </button>
        {depth + 1 < MAX_DEPTH && (
          <button
            type="button"
            disabled={full}
            onClick={() =>
              set([
                ...items,
                {
                  combinator: "or",
                  conditions: [{ left: "", operator: "equals", right: "" }],
                },
              ])
            }
          >
            Add group
          </button>
        )}
      </div>
    </div>
  );
}

export function IfForm({ p, onChange }: { p: Params; onChange: Change }) {
  return (
    <>
      <ConditionGroup value={p} onChange={onChange} />
      <Hint>
        The input continues on <strong>true</strong> or <strong>false</strong>;{" "}
        <strong>always</strong> receives{" "}
        <code>{"{condition, port, value}"}</code>. Values may use expressions
        such as <code>{"{{input.total}}"}</code>.
      </Hint>
    </>
  );
}

export function SwitchForm({ p, onChange }: { p: Params; onChange: Change }) {
  const cases = list(p.cases).map(obj);
  const setCases = (next: Params[]) => onChange({ ...p, cases: next });
  return (
    <>
      <ValueField
        label="Value to match"
        value={p.value}
        onChange={(v) => onChange(with_(p, "value", v))}
      />
      {cases.map((c, i) => {
        const byCondition = "condition" in c;
        const update = (next: Params) =>
          setCases(cases.map((x, j) => (j === i ? next : x)));
        return (
          <fieldset key={i} className="condition">
            <legend>Case {i + 1}</legend>
            <TextField
              label="Output name"
              value={c.port}
              placeholder={`case${i + 1}`}
              onChange={(v) => update({ ...c, port: v })}
            />
            <SelectField
              label="Matches when"
              value={byCondition ? "condition" : "equals"}
              options={[
                { value: "equals", label: "the value equals" },
                { value: "condition", label: "a condition holds" },
              ]}
              onChange={(v) => {
                const next: Params = { port: c.port };
                if (v === "condition")
                  next.condition = {
                    combinator: "and",
                    conditions: [{ left: "", operator: "equals", right: "" }],
                  };
                else next.equals = "";
                update(next);
              }}
            />
            {byCondition ? (
              <ConditionGroup
                value={obj(c.condition)}
                depth={1}
                onChange={(g) => update({ ...c, condition: g })}
              />
            ) : (
              <ValueField
                label="Equals"
                value={c.equals}
                onChange={(v) => update({ ...c, equals: v })}
              />
            )}
            <button
              type="button"
              onClick={() => setCases(cases.filter((_, j) => j !== i))}
            >
              Remove case
            </button>
          </fieldset>
        );
      })}
      <button
        type="button"
        disabled={cases.length >= MAX_CONDITIONS}
        onClick={() =>
          setCases([...cases, { port: `case${cases.length + 1}`, equals: "" }])
        }
      >
        Add case
      </button>
      <TextField
        label="Fallback output"
        value={p.fallback}
        placeholder="default"
        onChange={(v) => onChange(with_(p, "fallback", v || undefined))}
      />
      <Hint>
        The first matching case receives the input; otherwise the fallback does.
        Output names use letters, digits, <code>_</code> or <code>-</code> and
        must differ from each other, <code>out</code> and <code>error</code>.
        Each case gets its own output on the canvas.
      </Hint>
    </>
  );
}

export function LoopForm({ p, onChange }: { p: Params; onChange: Change }) {
  return (
    <>
      <ValueField
        label="Items"
        value={p.items}
        onChange={(v) => onChange(with_(p, "items", v))}
      />
      <NumberField
        label="Iteration limit"
        value={p.maxIterations}
        min={1}
        max={10000}
        step={1}
        placeholder="1000"
        onChange={(v) => onChange(with_(p, "maxIterations", v))}
      />
      <Hint>
        Nodes connected to <strong>each item</strong> run once per item, in
        order, with <code>{"{{item}}"}</code> and <code>{"{{index}}"}</code>.
        When all items are done, <strong>done</strong> receives the list of
        iteration results. Body nodes may only be reached from the loop. A run
        stopped inside a loop resumes at the iteration it stopped in.
      </Hint>
    </>
  );
}

export function SubworkflowForm({
  p,
  onChange,
  workflows,
}: {
  p: Params;
  onChange: Change;
  workflows?: { id: string; name: string }[];
}) {
  const current = typeof p.workflow === "string" ? p.workflow : "";
  return (
    <>
      {workflows?.length ? (
        <SelectField
          label="Workflow"
          value={current}
          options={[
            { value: "", label: "Choose a saved workflow" },
            ...workflows.map((w) => ({
              value: w.id,
              label: `${w.name} (${w.id})`,
            })),
            ...(current && !workflows.some((w) => w.id === current)
              ? [{ value: current, label: `${current} (missing)` }]
              : []),
          ]}
          onChange={(v) => onChange(with_(p, "workflow", v || undefined))}
        />
      ) : (
        <TextField
          label="Workflow id"
          value={p.workflow}
          onChange={(v) => onChange(with_(p, "workflow", v || undefined))}
        />
      )}
      <NumberField
        label="Version (empty: latest when the run reaches it)"
        value={p.version}
        min={1}
        step={1}
        onChange={(v) => onChange(with_(p, "version", v))}
      />
      <label className="check">
        <input
          type="checkbox"
          checked={"input" in p}
          onChange={(e) =>
            onChange(
              with_(p, "input", e.target.checked ? "{{input}}" : undefined),
            )
          }
        />
        Send a custom input (otherwise this node’s input)
      </label>
      {"input" in p && (
        <ValueField
          label="Input"
          value={p.input}
          onChange={(v) => onChange(with_(p, "input", v))}
        />
      )}
      <Hint>
        The version is recorded in the run, so a resumed run keeps using it. The
        sub-workflow runs with <strong>its own</strong> folder, HTTP and
        credential grants; grants of this workflow are not passed on. Nesting is
        limited to 8 levels and recursion is refused.
      </Hint>
    </>
  );
}

export function WaitForm({ p, onChange }: { p: Params; onChange: Change }) {
  const mode = p.mode === "event" ? "event" : "time";
  return (
    <>
      <SelectField
        label="Wait for"
        value={mode}
        options={[
          { value: "time", label: "A time" },
          { value: "event", label: "An event" },
        ]}
        onChange={(v) =>
          onChange(
            v === "event"
              ? { mode: "event", event: "" }
              : { mode: "time", seconds: 60 },
          )
        }
      />
      {mode === "time" ? (
        <NumberField
          label="Seconds"
          value={p.seconds}
          min={0}
          max={31536000}
          onChange={(v) => onChange(with_(p, "seconds", v))}
        />
      ) : (
        <TextField
          label="Event name"
          value={p.event}
          placeholder="invoice.paid"
          onChange={(v) => onChange(with_(p, "event", v))}
        />
      )}
      <Hint>
        The run is saved and pauses here; it survives closing the app. Resume it
        from the execution inspector or with <code>n3n runs resume-wait</code>{" "}
        (event waits also accept their one-time token through{" "}
        <code>n3n runs resume-token</code>). Waits do not resume by themselves
        yet: the background timer service comes later.
      </Hint>
    </>
  );
}

export function MergeForm({ p, onChange }: { p: Params; onChange: Change }) {
  const mode = typeof p.mode === "string" ? p.mode : "append";
  return (
    <>
      <SelectField
        label="Mode"
        value={mode}
        options={[
          { value: "append", label: "Append into one list" },
          { value: "waitAll", label: "Object keyed by input node" },
          { value: "first", label: "First live input" },
          { value: "byKey", label: "Join lists of objects by key" },
        ]}
        onChange={(v) => {
          const next = with_(p, "mode", v);
          if (v !== "byKey") delete next.key;
          onChange(next);
        }}
      />
      {mode === "byKey" && (
        <TextField
          label="Key"
          value={p.key}
          placeholder="id"
          onChange={(v) => onChange(with_(p, "key", v || undefined))}
        />
      )}
      <Hint>
        Combines the inputs that carry data; branches not taken are left out.
      </Hint>
    </>
  );
}

export function SetVariableForm({
  p,
  onChange,
}: {
  p: Params;
  onChange: Change;
}) {
  return (
    <>
      <TextField
        label="Variable name"
        value={p.name}
        placeholder="total"
        onChange={(v) => onChange(with_(p, "name", v))}
      />
      <ValueField
        label="Value"
        value={p.value}
        onChange={(v) => onChange(with_(p, "value", v))}
      />
      <Hint>
        Later nodes read it as <code>{"{{vars.name}}"}</code>. Names start with
        a letter or <code>_</code>; a run holds at most 256 variables.
      </Hint>
    </>
  );
}

/** Evaluate an expression in Rust against sample data (no side effects). */
export function ExpressionPreview({ language }: { language: number }) {
  const [expression, setExpression] = useState("input");
  const [sample, setSample] = useState('{"input": {}}');
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(
    null,
  );
  async function evaluate() {
    let env: unknown;
    try {
      env = JSON.parse(sample || "null");
    } catch (e) {
      setResult({
        ok: false,
        text:
          "Sample data is not valid JSON (" +
          (e instanceof Error ? e.message : String(e)) +
          ")",
      });
      return;
    }
    try {
      const r = await rpc<{ value: unknown }>("expr_eval", {
        expression,
        env,
        language,
      });
      setResult({ ok: true, text: JSON.stringify(r.value, null, 2) });
    } catch (e) {
      setResult({
        ok: false,
        text: e instanceof Error ? e.message : String(e),
      });
    }
  }
  return (
    <details className="form">
      <summary>Expression preview</summary>
      <TextField
        label="Expression (without {{ }})"
        value={expression}
        onChange={setExpression}
      />
      <TextField
        label="Sample data (JSON with input, nodes, vars)"
        value={sample}
        multiline
        onChange={setSample}
      />
      <button type="button" onClick={evaluate}>
        Evaluate
      </button>
      {result && (
        <pre
          className={result.ok ? "preview-value" : "field-error"}
          role={result.ok ? "status" : "alert"}
          data-testid="expression-result"
        >
          {result.text}
        </pre>
      )}
      <Hint>
        Evaluated by the engine with this workflow’s expression language (
        {language}) and the same limits as a run. Expressions cannot read files,
        the network, the clock or credentials.
      </Hint>
    </details>
  );
}
