---
name: canvas
description: 'Operate the active Openflow canvas and its semantic project files. Use this whenever the user asks to create, switch, or rename a canvas, inspect, add, move, rename or delete canvas nodes, arrange the view, or change entity, document and generation-node content: "connect these nodes", "find shot G51", "tidy the canvas", "在画布上加节点", "把这两个节点连上", "整理一下画布". Also use it to put confirmed production work on the canvas.'
metadata:
  version: "3.0.0"
  displayName: Canvas operations guide
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Canvas operations guide

The project is a Git-backed semantic project. Canvases store only view data; entities, documents and generation nodes are XML or Markdown files that references address. Use the canvas tools for layout and the file tools for content and structure.

The tools are available only when a project session exists. If they are missing, ask the user to open the target project; do not edit canvas JSON by hand.

## Workflow

1. Find symbols and media with `semantic_query`: search by name, id, alias, category or explicit target. Read the file with `read` before changing it, and reuse the returned revision.
2. Layout the current canvas with `getCanvas`. Add, update, move or delete nodes with `addCanvasNode`, `updateCanvasNode`, `moveCanvasNodes` and `deleteCanvasNodes`.
3. Edit entity, document and generation-node content with `write` or `edit`; both require the observed revision. Use `semantic_rename` to change an id and repair every reference in one transaction.
4. After a change, check `semantic_query` diagnostics for the file and `getCanvas` for the affected layout. Report only what the tools actually completed.

## Read by operation

| When | Read |
|---|---|
| Locating symbols, references, media or diagnostics | [Querying the project](references/operations.md#querying-the-project) for the query fields and caps |
| Creating, renaming or listing canvases | [Canvas management](references/operations.md#canvas-management) for file paths and the document shape |
| Adding, moving, updating or deleting nodes | [Nodes and layout](references/operations.md#nodes-and-layout) for node kinds, ids and positions |
| Writing node content, entity text or generation recipes | [Editing project sources](references/operations.md#editing-project-sources) for revisions, references and repair |
| Checking an example or recovering from a failed call | [Common tasks and failures](references/operations.md#common-tasks) |
| Turning a script, storyboard, or asset plan into executable nodes | [Canvas conversion for video production](references/videoProduction.md) for stage approval, content placement, and real media references |

Reply in the user's language. For creative production, build only the stage currently confirmed. Read back what was saved before moving forward. After a timeout, cancellation, or save failure, check whether the operation already took effect before retrying. When a required specification or tool is missing, state the gap and continue only with structural operations that do not depend on it.