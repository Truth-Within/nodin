import { Hint, NumberField, SelectField, TextField } from "./fields";

export function WorkflowSettings(props: {
  settings: Record<string, unknown>;
  onChange: (settings: Record<string, unknown>) => void;
}) {
  const put = (key: string, value: unknown) => {
    const next = { ...props.settings };
    if (value === undefined) delete next[key];
    else next[key] = value;
    props.onChange(next);
  };
  const language = props.settings.expressionLanguage === 2 ? "2" : "1";
  return (
    <details className="form">
      <summary>Workflow settings</summary>
      <NumberField
        label="Workflow timeout seconds"
        value={props.settings.timeout}
        min={0.01}
        max={86400}
        placeholder="3600"
        onChange={(v) => {
          const next = { ...props.settings };
          if (v === undefined) delete next.timeout;
          else next.timeout = v;
          props.onChange(next);
        }}
      />
      <Hint>
        Deadline for a whole execution. Empty uses the engine default of 3,600
        s; the engine limits values to 0.01–86,400 s.
      </Hint>
      <SelectField
        label="Expression language"
        value={language}
        options={[
          { value: "2", label: "2: operators, functions, text interpolation" },
          { value: "1", label: "1: whole-field references only (legacy)" },
        ]}
        onChange={(v) => put("expressionLanguage", v === "2" ? 2 : undefined)}
      />
      <label className="check">
        <input
          type="checkbox"
          checked={props.settings.strictExpressions === true}
          disabled={language === "1"}
          onChange={(e) =>
            put("strictExpressions", e.target.checked ? true : undefined)
          }
        />
        Strict expressions: a missing value is an error
      </label>
      <TextField
        label="Error workflow id"
        value={props.settings.errorWorkflow}
        placeholder="None"
        onChange={(v) => put("errorWorkflow", v || undefined)}
      />
      <Hint>
        Switching an existing workflow to language 2 changes how text such as{" "}
        <code>{"Hello {{input.name}}"}</code> is read, so review its parameters.
        The error workflow runs once, with the failed run’s id and error, when
        an execution fails or times out.
      </Hint>
    </details>
  );
}
