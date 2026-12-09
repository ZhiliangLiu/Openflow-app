---
name: canvas
description: 'Operate the active Openflow canvas with its live tools. Use this whenever the user asks to create, switch, or rename a canvas, inspect, add, move, rename, connect, or delete nodes, arrange or fit the view, or use a node function: "connect these nodes", "find shot G51", "tidy the canvas", "在画布上加节点", "把这两个节点连上", "整理一下画布". Also use it to put confirmed production work on the canvas.'
metadata:
  version: "2.2.0"
  displayName: Canvas operations guide
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Canvas operations guide

Use the enabled "Canvas Operations" tools to control the canvas that is currently running. The tools are available only when a canvas context exists. If the tools are missing, ask the user to open the target project's canvas and confirm the tools are enabled; do not bypass the tools by editing canvas JSON.

## Workflow

1. When the node IDs are known, read the targets directly. Otherwise use `getCanvas({})` to confirm the active canvas overview and `findCanvasNodes` to search by name, type or selection state. Query types with `getCanvas({ include: ["nodeTypes"] })` only when you need to add nodes.
2. Choose the operations below according to the user's request and wait for each return. Later calls use the IDs returned by the previous step; never guess IDs, node types, ports or node functions.
3. Use `getCanvasNodes` to read the target fields you need and `getCanvasEdges` to query local connections. To adjust node content, use `getNodeTools` to read the description and complete `parameters` of that node's functions, then call them through `nodeTools`.
4. After completing a structural change, call `fitCanvas` when needed to show the result, then use `getCanvasNodes` / `getCanvasEdges` to check only the affected nodes, names and connections. `arrangeCanvas` already fits the viewport, so do not call `fitCanvas` again. Report only what the tools actually completed.

## Read by operation

| When | Read |
|---|---|
| Locating nodes, edges, or long prompts | [Reading the canvas](references/operations.md#reading-the-canvas) for field selection, caps, pagination, and truncation |
| Creating, switching, or renaming canvases | [Canvas management](references/operations.md#canvas-management) for names and returned IDs |
| Creating, moving, selecting, deleting, wiring, arranging, or fitting | [Nodes and edges](references/operations.md#nodes-and-edges) for parameters, compatible ports, and allowed scope |
| Writing node content, configuring models, or generating media | [Calling node functions](references/operations.md#calling-node-functions) for schemas and generation authorization |
| Checking an example or recovering from a failed call | [Common tasks and failures](references/operations.md#common-tasks) |
| Turning a script, storyboard, or asset plan into executable nodes | [Canvas conversion for video production](references/videoProduction.md) for stage approval, content placement, and real media references |

Reply in the user's language. For creative production, build only the stage currently confirmed. Read back what was saved before moving forward. After a timeout, cancellation, or save failure, check whether the operation already took effect before retrying. When a required specification or tool is missing, state the gap and continue only with structural operations that do not depend on it.
