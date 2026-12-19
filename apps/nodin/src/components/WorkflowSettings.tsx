import { Hint, NumberField } from "./fields";

export function WorkflowSettings(props: {
  settings: Record<string, unknown>;
  onChange: (settings: Record<string, unknown>) => void;
}) {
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
    </details>
  );
}
