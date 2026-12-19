// Small accessible form controls. They only convert user input into JSON
// values; the Rust engine decides whether a configuration is valid.
import { useEffect, useId, useState } from "react";

export function Hint({ children }: { children: React.ReactNode }) {
  return <p className="field-hint">{children}</p>;
}

export function TextField(props: {
  label: string;
  value: unknown;
  onChange: (value: string) => void;
  placeholder?: string;
  multiline?: boolean;
}) {
  const id = useId();
  const value = typeof props.value === "string" ? props.value : "";
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      {props.multiline ? (
        <textarea
          id={id}
          className="short"
          value={value}
          placeholder={props.placeholder}
          onChange={(e) => props.onChange(e.target.value)}
        />
      ) : (
        <input
          id={id}
          value={value}
          placeholder={props.placeholder}
          onChange={(e) => props.onChange(e.target.value)}
        />
      )}
    </div>
  );
}

/** Number input; an empty field reports `undefined` (key removed). */
export function NumberField(props: {
  label: string;
  value: unknown;
  onChange: (value: number | undefined) => void;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
}) {
  const id = useId();
  const external = typeof props.value === "number" ? String(props.value) : "";
  const [draft, setDraft] = useState(external);
  useEffect(() => setDraft(external), [external]);
  const invalid = draft !== "" && !Number.isFinite(Number(draft));
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      <input
        id={id}
        type="number"
        inputMode="decimal"
        min={props.min}
        max={props.max}
        step={props.step ?? "any"}
        placeholder={props.placeholder}
        value={draft}
        aria-invalid={invalid || undefined}
        onChange={(e) => {
          const text = e.target.value;
          setDraft(text);
          if (text === "") props.onChange(undefined);
          else if (Number.isFinite(Number(text))) props.onChange(Number(text));
        }}
      />
      {invalid && (
        <p className="field-error" role="alert">
          Enter a number.
        </p>
      )}
    </div>
  );
}

export function SelectField(props: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  onChange: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      <select
        id={id}
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
      >
        {props.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

/** Any JSON value: plain text (strings and {{references}}) or parsed JSON. */
export function ValueField(props: {
  label: string;
  value: unknown;
  onChange: (value: unknown) => void;
  defaultMode?: "text" | "json";
}) {
  const id = useId();
  const isText = typeof props.value === "string";
  const initialMode =
    props.value === undefined
      ? props.defaultMode || "text"
      : isText
        ? "text"
        : "json";
  const [mode, setMode] = useState<"text" | "json">(initialMode);
  const render = (v: unknown, m: "text" | "json") =>
    m === "text"
      ? typeof v === "string"
        ? v
        : v === undefined
          ? ""
          : JSON.stringify(v)
      : v === undefined
        ? ""
        : JSON.stringify(v, null, 2);
  const [draft, setDraft] = useState(render(props.value, initialMode));
  const [error, setError] = useState("");
  const external = JSON.stringify(props.value ?? null);
  useEffect(() => {
    // Follow external changes (e.g. Advanced JSON) without clobbering a draft.
    try {
      if (
        mode === "json" &&
        draft &&
        JSON.stringify(JSON.parse(draft)) === external
      )
        return;
    } catch {
      /* draft is mid-edit */
    }
    if (mode === "text" && JSON.stringify(draft) === external) return;
    setDraft(render(props.value, mode));
    setError("");
  }, [external]);
  function commit(text: string, m: "text" | "json") {
    setDraft(text);
    if (m === "text") {
      setError("");
      props.onChange(text);
      return;
    }
    try {
      props.onChange(JSON.parse(text));
      setError("");
    } catch (e) {
      setError(
        "Not valid JSON (" +
          (e instanceof Error ? e.message : String(e)) +
          "). The previous value is kept.",
      );
    }
  }
  return (
    <div className="field">
      <div className="field-row">
        <label htmlFor={id}>{props.label}</label>
        <select
          aria-label={`${props.label} format`}
          value={mode}
          onChange={(e) => {
            const m = e.target.value as "text" | "json";
            setMode(m);
            const text = render(props.value, m);
            commit(text, m);
          }}
        >
          <option value="text">Text</option>
          <option value="json">JSON</option>
        </select>
      </div>
      {mode === "text" ? (
        <input
          id={id}
          value={draft}
          onChange={(e) => commit(e.target.value, "text")}
        />
      ) : (
        <textarea
          id={id}
          className="short"
          value={draft}
          aria-invalid={!!error || undefined}
          onChange={(e) => commit(e.target.value, "json")}
        />
      )}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
