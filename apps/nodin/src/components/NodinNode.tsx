import {
  Handle,
  NodeProps,
  Position,
  useUpdateNodeInternals,
} from "@xyflow/react";
import { useEffect } from "react";
import { FlowNode, outputPorts, portText } from "../graph";

const KNOWN = ["true", "false", "out", "body", "done", "error"];
const portClass = (p: string) =>
  KNOWN.includes(p) ? `port-${p}` : "port-case";

/** Canvas node: one input, and one labelled output per engine port. */
export function NodinNode({ id, data, selected }: NodeProps<FlowNode>) {
  const ports = outputPorts(data.kind, data.parameters);
  const portKey = ports.join("\u0000");
  const updateNodeInternals = useUpdateNodeInternals();
  // Handles change with switch cases: React Flow must re-measure them, or
  // connections to a new case output are not accepted.
  useEffect(() => updateNodeInternals(id), [id, portKey, updateNodeInternals]);
  const status = data.runStatus;
  return (
    <div
      className={
        "nodin-node" +
        (status ? ` status-${status}` : "") +
        (selected ? " selected" : "")
      }
      data-node-id={id}
      data-kind={data.kind}
      data-status={status || undefined}
      title={status ? `${data.kind} — ${status}` : data.kind}
    >
      <Handle type="target" position={Position.Top} aria-label="Input" />
      <div className="nodin-node-kind">{data.kind}</div>
      <div className="nodin-node-id">
        {id.length > 18 ? id.slice(0, 18) + "…" : id}
      </div>
      {status && (
        <div className="nodin-node-status">{status.replace("_", " ")}</div>
      )}
      {ports.length > 1 && (
        <div className="nodin-ports" aria-hidden="true">
          {ports.map((p) => (
            <span key={p} className={`port-label ${portClass(p)}`}>
              {portText(p)}
            </span>
          ))}
        </div>
      )}
      {ports.map((p, i) => (
        <Handle
          key={p}
          id={p}
          type="source"
          position={Position.Bottom}
          className={portClass(p)}
          aria-label={`Output ${portText(p)}`}
          data-port={p}
          style={{ left: `${((i + 1) / (ports.length + 1)) * 100}%` }}
        />
      ))}
    </div>
  );
}
