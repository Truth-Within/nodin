// A form generated from a node descriptor's parameter schema (ADR-001), used
// for node types without a hand-written form (for example installed
// plugins). Only top-level properties are rendered; anything else stays in
// the Advanced JSON editor. Validation remains in the Rust engine.
import {
  Hint,
  NumberField,
  SelectField,
  TextField,
  ValueField,
} from "./fields";

export type JsonSchema = {
  type?: string | string[];
  title?: string;
  enum?: unknown[];
  minimum?: number;
  maximum?: number;
  default?: unknown;
  properties?: Record<string, JsonSchema>;
};

type Params = Record<string, unknown>;

const typeOf = (s: JsonSchema) =>
  Array.isArray(s.type) ? s.type.find((t) => t !== "null") : s.type;

export function SchemaForm({
  schema,
  parameters,
  onChange,
}: {
  schema: JsonSchema;
  parameters: Params;
  onChange: (parameters: Params) => void;
}) {
  const entries = Object.entries(schema.properties ?? {});
  if (entries.length === 0) return <Hint>No parameters.</Hint>;
  const set = (key: string, value: unknown) => {
    const next = { ...parameters };
    if (value === undefined || value === "") delete next[key];
    else next[key] = value;
    onChange(next);
  };
  return (
    <>
      {entries.map(([key, s]) => {
        const label = s.title ?? key;
        const value = parameters[key];
        const placeholder =
          s.default === undefined
            ? undefined
            : String(JSON.stringify(s.default));
        if (s.enum && s.enum.every((v) => typeof v === "string")) {
          return (
            <SelectField
              key={key}
              label={label}
              value={typeof value === "string" ? value : ""}
              options={[
                { value: "", label: "(default)" },
                ...(s.enum as string[]).map((v) => ({ value: v, label: v })),
              ]}
              onChange={(v) => set(key, v)}
            />
          );
        }
        switch (typeOf(s)) {
          case "string":
            return (
              <TextField
                key={key}
                label={label}
                value={value}
                placeholder={placeholder}
                onChange={(v) => set(key, v)}
              />
            );
          case "number":
          case "integer":
            return (
              <NumberField
                key={key}
                label={label}
                value={value}
                min={s.minimum}
                max={s.maximum}
                step={typeOf(s) === "integer" ? 1 : undefined}
                placeholder={placeholder}
                onChange={(v) => set(key, v)}
              />
            );
          default:
            return (
              <ValueField
                key={key}
                label={label}
                value={value}
                onChange={(v) => set(key, v)}
              />
            );
        }
      })}
      {schema.properties && (
        <Hint>
          Generated from the node type’s parameter schema. Empty fields use the
          defaults shown.
        </Hint>
      )}
    </>
  );
}
