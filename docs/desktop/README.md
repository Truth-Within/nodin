> For the active Rust editor see [editor.md](editor.md).

> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# Desktop guide
Launch the installed nodin application or run `n3n dev` from source. On first use, create a workflow or import `examples/hello.json`.

Click or drag library entries to add nodes. Drag a node to move it. Click an output handle, then a target input handle to connect them. Click a connection to remove it. Scroll to zoom and drag the empty canvas to pan. Arrange gives a simple grid layout. The minimap shows node positions.

Select a node, edit its JSON parameters and choose Apply node changes. Use {{input.field}}, {{variables.name}}, or {{nodes.nodeId.field}} references. References are lookups, not JavaScript expressions. Configure retries and a breakpoint in the inspector. Breakpoints pause before the node; approving resumes execution. This is not a full step debugger.

Save persists a version; Run saves then executes. Inspect an execution to see outputs/errors and color the graph. Cancelling propagates to delay and process nodes; HTTP cancellation is bounded by its request timeout. Ctrl+S saves, Ctrl+Z undoes, Ctrl+C/Ctrl+V duplicate a selected node, and Delete removes it.

Open Variables & capabilities for grants and interval scheduling. Capability approval uses a native dialog. Saving a changed graph or variables revokes earlier grants: review and grant again. Closing the window does not stop an enabled background engine. Scheduling is opt-in.

Current limitations: one selected node at a time, no annotation nodes, no nested canvas, JSON-only ports, no sophisticated auto-layout, no schema-driven parameter forms, and no unsaved-change close prompt.
