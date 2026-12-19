type Props = {
  name: string;
  onNameChange: (name: string) => void;
  onNew: () => void;
  onSave: () => void;
  onValidate: () => void;
  onRun: () => void;
  onDelete: () => void;
  canDelete: boolean;
  dirty: boolean;
  onToggleTheme: () => void;
  busy: boolean;
};

export function Toolbar(props: Props) {
  return (
    <header>
      <strong>⨝ nodin</strong>
      <span className="tagline">The Knot Tied Inside.</span>
      <input
        aria-label="Workflow name"
        value={props.name}
        onChange={(e) => props.onNameChange(e.target.value)}
      />
      <span className="dirty" aria-live="polite">
        {props.dirty ? "Unsaved changes" : ""}
      </span>
      <button onClick={props.onNew}>New</button>
      <button onClick={props.onValidate}>Validate</button>
      <button onClick={props.onSave}>Save</button>
      <button className="primary" disabled={props.busy} onClick={props.onRun}>
        {props.busy ? "Running…" : "Run workflow"}
      </button>
      <button
        className="danger-outline"
        disabled={!props.canDelete || props.busy}
        onClick={props.onDelete}
      >
        Delete
      </button>
      <button onClick={props.onToggleTheme}>Theme</button>
    </header>
  );
}
