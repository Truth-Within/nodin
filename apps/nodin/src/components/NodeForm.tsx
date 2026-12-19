// Typed parameter forms per built-in node type. Forms only edit the keys
// they know about and preserve any other parameter. Validation and
// execution rules remain in the Rust engine.
import {
  Hint,
  NumberField,
  SelectField,
  TextField,
  ValueField,
} from "./fields";
import { JsonSchema, SchemaForm } from "./SchemaForm";
import {
  IfForm,
  LoopForm,
  MergeForm,
  SetVariableForm,
  SubworkflowForm,
  SwitchForm,
  WaitForm,
} from "./ControlForms";

type Params = Record<string, unknown>;
type Props = {
  kind: string;
  parameters: unknown;
  credentials: { id: string }[];
  onChange: (parameters: Params) => void;
  /** Parameter schema from the node registry, for types without a form. */
  schema?: JsonSchema;
  /** Saved workflows, offered by the sub-workflow form. */
  workflows?: { id: string; name: string }[];
};

const HTTP_METHODS = [
  "GET",
  "HEAD",
  "POST",
  "PUT",
  "PATCH",
  "DELETE",
  "OPTIONS",
];

/** Node types with a typed form; others use the Advanced JSON editor. */
export function hasForm(kind: string): boolean {
  if (kind === "logic.if@2") return true;
  kind = kind.split("@")[0];
  return (
    [
      "trigger.manual",
      "data.identity",
      "flow.approval",
      "data.set",
      "data.map",
      "logic.if",
      "flow.delay",
      "flow.fail",
      "http.request",
      "logic.switch",
      "flow.loop",
      "flow.merge",
      "flow.subworkflow",
      "flow.wait",
      "data.setVariable",
    ].includes(kind) || kind.startsWith("file.")
  );
}

export function NodeForm({
  kind: typeName,
  parameters,
  credentials,
  onChange,
  schema,
  workflows,
}: Props) {
  // Hand-written forms cover version 1 of each built-in type.
  const kind = typeName.endsWith("@1") ? typeName.slice(0, -2) : typeName;
  const p: Params =
    parameters && typeof parameters === "object" && !Array.isArray(parameters)
      ? (parameters as Params)
      : {};
  const set = (key: string, value: unknown) => {
    const next = { ...p };
    if (value === undefined) delete next[key];
    else next[key] = value;
    onChange(next);
  };
  switch (kind) {
    case "logic.if@2":
      return <IfForm p={p} onChange={onChange} />;
    case "logic.switch":
      return <SwitchForm p={p} onChange={onChange} />;
    case "flow.loop":
      return <LoopForm p={p} onChange={onChange} />;
    case "flow.merge":
      return <MergeForm p={p} onChange={onChange} />;
    case "flow.subworkflow":
      return (
        <SubworkflowForm p={p} onChange={onChange} workflows={workflows} />
      );
    case "flow.wait":
      return <WaitForm p={p} onChange={onChange} />;
    case "data.setVariable":
      return <SetVariableForm p={p} onChange={onChange} />;
    case "trigger.manual":
    case "data.identity":
      return <Hint>No parameters. Passes its input through unchanged.</Hint>;
    case "flow.approval":
      return (
        <Hint>
          No parameters. Execution pauses here until someone approves it in the
          execution inspector or with <code>n3n runs approve</code>.
        </Hint>
      );
    case "data.set":
      return (
        <>
          <ValueField
            label="Value"
            value={p.value}
            onChange={(v) => set("value", v)}
          />
          <Hint>
            Text such as <code>{"{{input.name}}"}</code> is replaced with the
            referenced value when the whole field is a reference.
          </Hint>
        </>
      );
    case "data.map":
      return (
        <>
          <ValueField
            label="Items"
            value={p.items}
            defaultMode="json"
            onChange={(v) => set("items", v)}
          />
          <ValueField
            label="Template"
            value={p.template}
            defaultMode="json"
            onChange={(v) => set("template", v)}
          />
          <Hint>
            Items must resolve to an array (at most 10,000 entries). The
            template is applied to each entry; use{" "}
            <code>{"{{item.field}}"}</code> references.
          </Hint>
        </>
      );
    case "logic.if":
      return (
        <>
          <ValueField
            label="Left value"
            value={p.left}
            onChange={(v) => set("left", v)}
          />
          <ValueField
            label="Equals"
            value={p.equals}
            onChange={(v) => set("equals", v)}
          />
          <Hint>
            Follows the <strong>true</strong> output when both values are
            exactly equal (JSON equality), otherwise <strong>false</strong>. The{" "}
            <strong>always</strong> output receives the result either way.
          </Hint>
        </>
      );
    case "flow.delay":
      return (
        <NumberField
          label="Delay seconds"
          value={p.seconds}
          min={0}
          max={86400}
          onChange={(v) => set("seconds", v)}
        />
      );
    case "flow.fail":
      return (
        <>
          <TextField
            label="Failure message"
            value={p.message}
            placeholder="Requested failure"
            onChange={(v) => set("message", v || undefined)}
          />
          <label className="check">
            <input
              type="checkbox"
              checked={p.retryable === false}
              onChange={(e) =>
                set("retryable", e.target.checked ? false : undefined)
              }
            />
            Permanent failure (never retried)
          </label>
        </>
      );
    case "http.request":
      return (
        <>
          <TextField
            label="URL"
            value={p.url}
            placeholder="https://service.example/api"
            onChange={(v) => set("url", v)}
          />
          <SelectField
            label="Method"
            value={typeof p.method === "string" ? p.method : "GET"}
            options={HTTP_METHODS.map((m) => ({ value: m, label: m }))}
            onChange={(v) => set("method", v)}
          />
          <NumberField
            label="Request timeout seconds"
            value={p.timeout}
            min={0.01}
            max={300}
            placeholder="30"
            onChange={(v) => set("timeout", v)}
          />
          <SelectField
            label="Bearer credential"
            value={typeof p.credential === "string" ? p.credential : ""}
            options={[
              { value: "", label: "None" },
              ...credentials.map((c) => ({ value: c.id, label: c.id })),
              ...(typeof p.credential === "string" &&
              !credentials.some((c) => c.id === p.credential)
                ? [{ value: p.credential, label: `${p.credential} (missing)` }]
                : []),
            ]}
            onChange={(v) => set("credential", v || undefined)}
          />
          <label className="check">
            <input
              type="checkbox"
              checked={"json" in p}
              onChange={(e) => set("json", e.target.checked ? {} : undefined)}
            />
            Send a JSON request body
          </label>
          {"json" in p && (
            <ValueField
              label="JSON body"
              value={p.json}
              defaultMode="json"
              onChange={(v) => set("json", v)}
            />
          )}
          <Hint>
            Requires an HTTP grant for this origin and method (Access tab), and
            a separate credential grant when a credential is selected.
          </Hint>
        </>
      );
    default:
      if (kind.startsWith("file.")) {
        return (
          <>
            <TextField
              label="Folder alias"
              value={p.folder}
              placeholder="default"
              onChange={(v) => set("folder", v || undefined)}
            />
            <TextField
              label={kind === "file.list" ? "Folder path" : "Relative path"}
              value={p.path}
              placeholder={kind === "file.list" ? "." : "notes/output.txt"}
              onChange={(v) => set("path", v)}
            />
            {kind === "file.create" && (
              <TextField
                label="File text"
                value={p.text}
                multiline
                onChange={(v) => set("text", v)}
              />
            )}
            <Hint>
              Paths are relative to the folder granted under this alias (Access
              tab); leave the alias empty to use <code>default</code>.{" "}
              {kind === "file.create" &&
                "Existing files are never overwritten."}
            </Hint>
          </>
        );
      }
      if (schema?.properties)
        return (
          <SchemaForm schema={schema} parameters={p} onChange={onChange} />
        );
      return (
        <Hint>
          This node type has no form. Use the Advanced JSON editor below.
        </Hint>
      );
  }
}
