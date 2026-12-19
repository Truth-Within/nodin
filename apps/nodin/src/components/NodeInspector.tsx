import { useEffect, useState } from "react";
import { FlowNode, Retry } from "../graph";
import { NodeForm } from "./NodeForm";
import { ExpressionPreview } from "./ControlForms";
import { Hint, NumberField } from "./fields";
import { JsonSchema } from "./SchemaForm";

type Props = {
  node: FlowNode | undefined;
  credentials: { id: string }[];
  onParametersChange: (parameters: unknown) => void;
  onRetryChange: (retry: Retry) => void;
  onTimeoutChange?: (timeout: number | undefined) => void;
  /** Expression language of the workflow being edited (1 or 2). */
  language?: number;
  workflows?: { id: string; name: string }[];
  notify: (message: string) => void;
  /** Parameter schemas from the node registry, keyed by type. */
  schemas?: Record<string, JsonSchema>;
};

// Engine defaults (crates/nodin-core: Retry::default).
const DEFAULT_RETRY: Retry = { attempts: 1, backoff: 0.2 };

export function NodeInspector(props: Props) {
  const { node } = props;
  const parameters = node?.data.parameters;
  const external = JSON.stringify(parameters ?? null, null, 2);
  const [config, setConfig] = useState(external);
  const [jsonError, setJsonError] = useState("");
  useEffect(() => {
    setConfig(external);
    setJsonError("");
  }, [node?.id, external]);
  if (!node) {
    return (
      <>
        <h2>Node configuration</h2>
        <p className="muted">
          Select a node to edit its parameters. Connect the lower handle to
          another node’s upper handle.
        </p>
      </>
    );
  }
  const retry = node.data.retry || DEFAULT_RETRY;
  return (
    <>
      <h2>Node configuration</h2>
      <p className="node-heading">
        <strong className="node-kind">{node.data.kind}</strong>
        <code>{node.id}</code>
      </p>
      <section aria-label="Node parameters" className="form">
        <NodeForm
          key={node.id}
          kind={node.data.kind}
          parameters={parameters}
          credentials={props.credentials}
          onChange={props.onParametersChange}
          schema={props.schemas?.[node.data.kind.replace(/@1$/, "")]}
          workflows={props.workflows}
        />
      </section>
      <details className="form" open={!!node.data.retry}>
        <summary>Retry policy</summary>
        <NumberField
          label="Attempts"
          value={retry.attempts}
          min={1}
          max={10}
          step={1}
          onChange={(v) =>
            props.onRetryChange({
              ...retry,
              attempts: v ?? DEFAULT_RETRY.attempts,
            })
          }
        />
        <NumberField
          label="Backoff seconds"
          value={retry.backoff}
          min={0}
          max={60}
          step={0.1}
          onChange={(v) =>
            props.onRetryChange({
              ...retry,
              backoff: v ?? DEFAULT_RETRY.backoff,
            })
          }
        />
        <Hint>
          The engine accepts 1–10 attempts and 0–60 s backoff, doubling the wait
          after each failed attempt. Retries can repeat external effects.
        </Hint>
      </details>
      {props.onTimeoutChange && (
        <details className="form" open={typeof node.data.timeout === "number"}>
          <summary>Node timeout</summary>
          <NumberField
            label="Timeout seconds"
            value={node.data.timeout}
            min={0.01}
            max={86400}
            placeholder="Workflow deadline"
            onChange={props.onTimeoutChange}
          />
          <Hint>
            Each attempt of this node may take at most this long (0.01–86,400
            s); empty uses only the workflow deadline. A timeout follows the{" "}
            <strong>on error</strong> output when one is connected.
          </Hint>
        </details>
      )}
      <ExpressionPreview language={props.language ?? 1} />
      <details className="form">
        <summary>Advanced JSON</summary>
        <textarea
          aria-label="Node parameters JSON"
          value={config}
          aria-invalid={!!jsonError || undefined}
          onChange={(e) => setConfig(e.target.value)}
        />
        {jsonError && (
          <p className="field-error" role="alert">
            {jsonError}
          </p>
        )}
        <button
          onClick={() => {
            try {
              props.onParametersChange(JSON.parse(config));
              setJsonError("");
              props.notify("Parameters applied; save to persist");
            } catch (e) {
              const text =
                "Parameters were not changed: invalid JSON (" +
                (e instanceof Error ? e.message : String(e)) +
                ")";
              setJsonError(text);
              props.notify(text);
            }
          }}
        >
          Apply parameters
        </button>
      </details>
    </>
  );
}
