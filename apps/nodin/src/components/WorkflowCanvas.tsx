import {
  ReactFlow,
  Background,
  Controls,
  MiniMap,
  Connection,
  Edge,
  Node,
  OnEdgesChange,
  OnNodesChange,
} from "@xyflow/react";
import { NodinNode } from "./NodinNode";

// Module scope keeps the object identity stable across renders.
const nodeTypes = { nodin: NodinNode };

type Props = {
  nodes: Node[];
  edges: Edge[];
  onNodesChange: OnNodesChange<Node>;
  onEdgesChange: OnEdgesChange<Edge>;
  onConnect: (connection: Connection) => void;
  onBeforeDelete: (change: {
    nodes: Node[];
    edges: Edge[];
  }) => Promise<boolean>;
  onSelectNode: (node: Node) => void;
  onDropKind: (kind: string) => void;
  light: boolean;
};

export function WorkflowCanvas(props: Props) {
  return (
    <section
      className="canvas"
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault();
        props.onDropKind(e.dataTransfer.getData("nodin/type"));
      }}
    >
      <ReactFlow
        nodes={props.nodes}
        nodeTypes={nodeTypes}
        edges={props.edges}
        onNodesChange={props.onNodesChange}
        onEdgesChange={props.onEdgesChange}
        onConnect={props.onConnect}
        onBeforeDelete={props.onBeforeDelete}
        deleteKeyCode={["Backspace", "Delete"]}
        onNodeClick={(_, n) => props.onSelectNode(n)}
        fitView
        colorMode={props.light ? "light" : "dark"}
      >
        <Background />
        <Controls />
        <MiniMap />
      </ReactFlow>
    </section>
  );
}
