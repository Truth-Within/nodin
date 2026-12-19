import { Node } from "@xyflow/react";

type Props = {
  node: Node | undefined;
  config: string;
  onConfigChange: (text: string) => void;
  onApply: () => void;
};

export function NodeInspector(props: Props) {
  return (
    <>
      <h2>Node configuration</h2>
      {props.node ? (
        <>
          <p>{String(props.node.data.kind)}</p>
          <textarea
            aria-label="Node parameters JSON"
            value={props.config}
            onChange={(e) => props.onConfigChange(e.target.value)}
          />
          <button onClick={props.onApply}>Apply parameters</button>
        </>
      ) : (
        <p className="muted">
          Select a node to edit its parameters. Connect the lower handle to
          another node’s upper handle.
        </p>
      )}
    </>
  );
}
