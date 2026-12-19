type Props = {
  name: string;
  onNameChange: (name: string) => void;
  onNew: () => void;
  onSave: () => void;
  onRun: () => void;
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
      <button onClick={props.onNew}>New</button>
      <button onClick={props.onSave}>Save</button>
      <button className="primary" disabled={props.busy} onClick={props.onRun}>
        {props.busy ? "Running…" : "Run workflow"}
      </button>
      <button onClick={props.onToggleTheme}>Theme</button>
    </header>
  );
}
