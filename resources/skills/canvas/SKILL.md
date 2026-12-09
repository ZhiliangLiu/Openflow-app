---
name: canvas
description: Openflow canvas operations guide. Use the canvas tools to create, switch and rename canvases; add, move, rename, connect and delete nodes; auto-arrange a whole canvas and adjust the viewport; and call functions registered on a node. Use it when the user asks to operate the current canvas or build a node flow.
metadata:
  version: "2.1.0"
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

For story or video production, first read [Production stages and confirmation](references/videoProduction.md#0-stage-by-stage-collaboration). By default, implement only the currently confirmed stage: collect information step by step, then show the stage result and ask for adjustments, and wait for the user to explicitly continue. Do not create all storyboards and generation nodes at once just because the user says "make a short film", and do not treat a failed question, a skipped question or silence as confirmation.

By default, generate character, scene and prop assets from the complete script of this run, then split it into multi-shot segments. One segment corresponds to one video prompt and one video node, and the assets feed multi-reference generation directly. Before writing asset prompts, read [Asset image specification](../script/references/assetGuide.md); before writing video prompts, read [Segment production guide](../script/references/productionGuide.md). A character's facial close-up and full front/side/back three-view sheet must not be reduced to a single generic story image.

Links in this document are relative to the current file's directory. For cross-skill `script` specifications, locate them by the actual `location` in `available_skills`. When a dependency is missing, state what is missing and continue only with structural operations that do not depend on it; never reconstruct a specification from its summary.

The notation below means "tool name (argument object)". Call the corresponding tool directly without wrapping it in an extra `{ name, args }` layer; only `nodeTools` itself takes `name` and `args` parameters.

## Reading the canvas

All five read tools accept an optional `canvasId` that confirms the currently active canvas; it cannot be used to read a canvas that is not active. Each response is limited to 64 KiB and no whole-canvas snapshot is provided:

| Tool | Parameters and returns |
| --- | --- |
| `getCanvas` | By default returns `id`, node count, edge count, selected count and `viewport`. `include: ["canvases"]` queries the `{ id, name }` canvas list; `include: ["nodeTypes"]` queries `{ type, label }` of `availableNodeTypes`. The two list kinds share pagination; `limit` defaults to 30 and is capped at 100. |
| `findCanvasNodes` | Filters by `query` (ID or complete name), `types` (at most 20 types) and `selectedOnly`; when filters are omitted it pages through the list. Returns `nodes` summaries, with name previews of at most 512 characters; `limit` defaults to 30 and is capped at 100. |
| `getCanvasNodes` | `nodeIds` takes 1–20 per call and must not repeat; `fields` defaults to `label/type/position` and also accepts `ports/data/outputs`. `dataKeys` restricts which own properties of data are needed, at most 20; returns `nodes` projections. |
| `getCanvasEdges` | `nodeIds` is optional and capped at 20; `direction` takes `incoming/outgoing/both` and defaults to `both`; only when IDs are omitted does it page through all edges. Returns `edges`; `limit` defaults to 100 and is capped at 200. |
| `getNodeTools` | `nodeIds` takes 1–20 per call and must not repeat, and `names` may filter by up to 20 complete function names. Returns `nodeTools` (with `nodeId/name/description/parameters`); `limit` defaults to 20 and is capped at 50. Schemas are not truncated; an oversized single item returns an explicit error. |

For pagination, check `hasMore` / `nextCursor`, keep all original query parameters and replace only `cursor`. Node filtering and edge queries scan at most 2000 items per call; even when the current `nodes` / `edges` are empty, `hasMore: true` means the scan has not finished. `totalNodes` / `totalEdges` are totals for the whole canvas, not the number of filter hits. Do not parse or construct cursors yourself; query again after a cursor expires. `selectedOnly` filters by the selection state at the time each page is read, and user edits can change results, so do not treat pagination as a frozen snapshot.

A single node can also be large internally. `getCanvasNodes` uses `path` to select a subpath inside a projection, for example `path: ["data", "promptModel"]` or `["outputs", "text", "value"]`, and returns the `value` at that path; the first segment must be one of the six projection fields, and `ports` maps to the node's `data.handles`. Arrays and objects page with `valueOffset` / `valueLimit`, defaulting to 0 / 30 and capped at 100 items; strings split with `textOffset` / `textLimit`, defaulting to 0 / 1000 and capped at 4000 characters. When `valueOffset` or `textOffset` is greater than 0, `path` is required so that all projection fields do not shift together. A path accesses own properties only and cannot read inherited properties.

A `path` has at most 64 levels, each segment at most 256 characters (empty keys of JSON objects are allowed), and the whole path is at most 2048 bytes of JSON UTF-8. On reaching the path depth or byte boundary, it returns `pathDepthLimit` / `pathBytesLimit`; never mistake such a marker for having read the complete content. Oversized keys are marked with `keyTooLong` and provide a `nextOffset` to continue reading later fields.

Top-level `hasMore/nextCursor` means some nodes have not been returned; keep the original parameters and continue node pagination. A node's `truncated` means that node's value was not read in full. When handling any truncated item, query only the node it belongs to, use that item's path and offsets, and do not carry the original `cursor`. Specific rules:

- `text`: continue reading with that item's `path` and its `nextOffset` as `textOffset`; `entries`: continue reading with that item's `path` and its `nextOffset` as `valueOffset`. No `nextOffset` means the path has reached its end; the marker may still appear because only the latter half was returned this time.
- `depth/budget`: start a new detail query with that item's `path` and narrow the read range; when re-reading a path, do not carry the original query's `cursor`.
- `pathDepthLimit/pathBytesLimit/keyTooLong/circular` mean the content cannot be fully expanded. With `keyTooLong`, the returned `nextOffset` can skip that key and continue reading later fields, but the skipped value is still not obtained; do not retry a hard limit repeatedly or treat it as complete content.

Read only the fields you need from node content, and after finding truncation fill in along the path instead of expanding into a whole-canvas read. When a text file path already exists, hand it to the file reading tool; when verifying the full text, include both the pieces already read and the continuation pieces.

Process whole-canvas tasks page by page and record progress, keeping only the current batch, a cumulative summary and the cursor in context; do not accumulate all details. Adding or deleting across the whole canvas can invalidate a traversal cursor; query again and check against processed IDs or results to avoid repeating work. After nodes are added or deleted, or the canvas is switched, rediscover the relevant functions with `getNodeTools`.

## Canvas management

| Tool | Parameters | Behaviour and returns |
| --- | --- | --- |
| `addCanvas` | `{ name? }` | Creates a blank canvas and switches to it; when the name is omitted, automatically uses an unoccupied "画布N" (Canvas N). Returns an overview of the newly active canvas. |
| `switchCanvas` | `{ canvasId }` | Waits for current changes to be saved, then switches to the specified canvas and returns an overview of the newly active one. |
| `renameCanvas` | `{ canvasId?, name }` | When the ID is omitted, renames the active canvas and also changes the JSON file name. Returns an overview of the active canvas after the operation. |

After trimming leading and trailing whitespace, a name is 1–120 characters, excludes the `.json` extension and must be a legal file name; it cannot contain path separators, characters that are illegal in file names or control characters, cannot end with a dot or use a system-reserved name. Existing files with the same name are not overwritten.

A canvas ID is tied to its file name, so re-read the returned ID after renaming. Renaming a non-active canvas does not switch to it. After a canvas is successfully created or switched with the tools above, later calls in this turn act on the new active canvas.

## Nodes and edges

| Tool | Parameters | Behaviour and returns |
| --- | --- | --- |
| `addNode` | `{ type, position: { x, y }, label? }` | Adds a node and returns node information; query its functions with `getNodeTools`. When no name is given, uses the type's `label`. |
| `moveNodes` | `{ moves: [{ nodeId, position: { x, y } }] }` | Moves in bulk and returns `nodes` node information. Nodes that cannot be dragged reject the operation. |
| `renameNodes` | `{ renames: [{ nodeId, label }] }` | Updates display names in bulk and returns `nodes` node information. Does not change node IDs. |
| `deleteNodes` | `{ nodeIds: [...] }` | Deletes nodes and their edges, returning `nodeIds`, `removedEdgeCount`, up to 100 `removedEdgeIds` and `truncated`; truncation affects only the receipt. |
| `connectNodes` | `{ connections: [{ source, sourceHandle, target, targetHandle }] }` | Connects output and input ports in bulk and returns `{ edges }`. When an identical connection already exists, returns the existing edge. |
| `deleteEdges` | `{ edgeIds: [...] }` | Deletes the specified edges and returns `edgeIds` plus related node information `nodes`. |
| `selectNodes` | `{ nodeIds: [...] }` | Replaces the current selection and returns `selectedCount`, up to 100 `selectedNodeIds` and `truncated`; an empty array clears the node selection. |
| `arrangeCanvas` | `{}` | Arranges the whole current canvas: lays top-level nodes out from left to right using their real sizes and edges, moves child nodes with their parents and fits the viewport automatically. Returns `arrangedCount`, up to 100 `arrangedNodeIds`, `truncated` and `viewport`; it does not change content, edges or selection and does not trigger generation. |
| `fitCanvas` | `{ nodeIds?: [...] }` | Adjusts the viewport and returns `fitted`, `viewport`, `nodeCount` and `truncated`; when `nodeIds` is passed it also returns up to 100 `nodeIds`, and when omitted it shows all nodes. |

`truncated` in the receipts of the operations above means only that the ID list was shortened; it does not mean the operation completed only a preview portion. Do not repeat an operation to obtain a complete receipt; use the read tools to check the affected range as needed.

### Parameter constraints

- `position` uses canvas coordinates, not on-screen pixel coordinates; `x` and `y` must be finite numbers. With grid snapping on, added and moved positions are rounded to the grid; trust the returned `node.position`.
- After trimming, a node `label` is 1–200 characters.
- `addNode` accepts only types in the current `availableNodeTypes` and does not accept arbitrary `data` or custom node IDs. To fill in content or set node parameters, use the registered node functions.
- The move, rename, delete and connect operations above take 1–64 items per batch, and a single item still uses an array parameter. If any item fails validation, the whole batch is not executed; an exception during execution does not mean side effects already produced roll back automatically, so read back before recovering.
- Tool top-level parameters use strict object validation; do not pass undeclared fields. `nodeTools.args` must also satisfy the parameter definition of the specific node function.
- Node IDs, canvas IDs and edge IDs are distinct identifiers; do not substitute display names for them.

### Connection rules

First read the ports at both ends with `getCanvasNodes({ nodeIds: [...], fields: ["ports"] })`; each port contains `id`, `type` and `dataType`, and possibly `label`. `source` and `target` are node IDs; `sourceHandle` and `targetHandle` are port IDs inside their respective nodes.

- Connect only from an output port with `type: "source"` to an input port with `type: "target"`.
- Use actual port IDs and do not guess from hint text such as "图片输入" (image input). Different nodes can have ports with the same name, so confirm the owning node as well.
- The tools inherit the canvas's and target node's connection validation; matching types do not guarantee a connection, because the target node may have extra rules. When a connection is rejected, check the latest ports and function descriptions; do not force a connection by editing JSON.
- Script and storyboard text are for planning and are not direct inputs to image or video generation nodes. First confirm assets such as characters and scenes, then rewrite all shots of the current segment into one dedicated video prompt; edges carry only the material actually used this time.
- After connecting media, check the target's actual reference order, then use `node:setPrompt` to write `{{ref N}}`, the asset name and its purpose. A successful connection does not mean the prompt has bound the asset; for detailed numbering and configuration checks see [Production conversion sections 3–4](references/videoProduction.md).
- When a node or edge forbids connecting, selecting, moving or deleting, respect the returned error. To delete a node with child nodes, delete the child nodes first or include them in the same delete batch; if this involves content the user did not ask to delete, define the scope first and do not widen the deletion on your own.

## Calling node functions

Use `nodeTools({ nodeId, name, args })`:

- `nodeId` and `name` must come from the same function listing; `name` keeps the complete `node:` prefix.
- Build `args` from that item's `parameters` JSON Schema, honouring required fields, enums and data structures; pass `{}` even for functions without parameters.
- Do not assume all nodes share the same set of functions; capabilities such as setting prompts, importing assets and generating media must follow what that node actually registers.
- To check or change generation configuration, read the current configuration and available model capabilities through `node:getConfig` when the listing provides it; change options with `node:setConfig` according to the actual parameter description, then check the returned result. Configuration changes do not trigger generation; keep using settings the user has already confirmed and do not re-select a model just because of an ordinary editing task.
- Before image or video generation, show the actual model, objects and count, specifications, prompt, references and cost, and wait for the user to explicitly approve the compute-spend plan; if the price is unknown, say it is unknown. Single images, samples, additions, regenerations and potentially billable retries all fall under the authorized scope, and a specific batch can be approved once. Use `askUser` when available; without it, ask in text and wait for a reply, and do not trigger generation without an answer. When no provider is specified, by default choose, in the order returned by the tools, an actually available Openflow model that meets the need; explicit user choices or already confirmed choices take precedence, and node automatic defaults must not be treated as the user's choice. When no applicable Openflow model exists, explain first and confirm an alternative provider or model.
- The return value is decided by the node function; it is `null` when there is none. The 64 KiB limit of the five canvas read tools does not apply to `nodeTools` business function results. A successful call does not automatically mean media generation succeeded; check the returned content and the latest node state.
- After creating a node, you can immediately query `getNodeTools` with the returned node ID and call functions without ending the current turn.

## Common tasks

### Turn a creative plan into an executable canvas

When a script, novel or creative production task needs to turn storyboards, assets and prompts into nodes, read [Canvas conversion for video production](references/videoProduction.md). It explains what goes into text nodes, how to reuse media and connect real dependencies, and how to verify that background generation has completed. For general parameters, this manual and the descriptions returned by the current tools still take precedence.

### Create a canvas and add nodes

Call `addCanvas({ "name": "storyboard draft" })`, then use `getCanvas({ "include": ["nodeTypes"] })` to query `availableNodeTypes` and pick a type that meets the user's request to pass as `addNode`'s `type`. For example, the position can be `{ "x": 120, "y": 160 }`; the name follows the user's intent. Record the returned `node.id`, use `getNodeTools` to query functions and call them to fill in node content, and finally call `fitCanvas({})`.

### Connect two existing nodes

Call `findCanvasNodes` to locate the two nodes by the name or selection state the user specified; skip the search when the IDs are known, and if nodes with the same name cannot be distinguished, clarify the target first. After reading the output and input ports with `getCanvasNodes`, put the actual IDs into the `connections` array of `connectNodes`. Check both ends of the returned `edges`, then focus on the two nodes as needed.

### Find and read a specified segment

For example, if the user specifies G51, first call `findCanvasNodes({ "query": "G51", "limit": 20 })` and confirm the target from the paginated results. Replace `TARGET_ID` below with the actual returned ID:

- Check the prompt and outputs: `getCanvasNodes({ "nodeIds": ["TARGET_ID"], "fields": ["label", "data", "outputs"], "dataKeys": ["prompt", "referenceOrder"] })`. The default fields exclude `ports/data/outputs`, so do not treat fields you did not request as empty.
- Read a long prompt: `getCanvasNodes({ "nodeIds": ["TARGET_ID"], "path": ["data", "prompt"], "textLimit": 4000 })`; use the returned `nextOffset` afterwards and do not infer it from the requested length yourself.
- Query the target's incoming edges: `getCanvasEdges({ "nodeIds": ["TARGET_ID"], "direction": "incoming", "limit": 100 })`; query callable functions: `getNodeTools({ "nodeIds": ["TARGET_ID"], "limit": 20 })`.

### Arrange nodes in bulk

Only when the user explicitly asks to arrange the whole current canvas, call `arrangeCanvas({})` once after confirming the target; do not compute every node's coordinates yourself and move them one by one. This tool reuses the canvas's existing arrange feature and does not accept `nodeIds` or any other partial-scope parameter.

When a node to be arranged has not been measured or cannot be moved, the tool returns an explicit error; do not guess sizes or bypass movement restrictions. An empty canvas returns an empty `arrangedNodeIds` as usual and performs no layout or viewport adjustment.

To arrange only specified shots or a subset of nodes, read their actual positions and the target range, adjust those nodes with the `moves` array of `moveNodes`, and show them with `fitCanvas({ "nodeIds": [...] })` as needed. When the user only asks to see content clearly, use `fitCanvas` directly and do not rearrange nodes. Never call `arrangeCanvas` for a partial arrangement that moves the user's other nodes, and never delete or rebuild nodes instead of moving them.

## Handling failures

- Node type not enabled, port missing, function not registered: query the latest state with `getCanvas({ include: ["nodeTypes"] })`, `getCanvasNodes` and `getNodeTools` respectively and adjust the operation; do not guess substitute functions.
- Canvas closed, user switched project or canvas manually, context of this turn invalid: stop using old IDs and ask the user to send the request again on the target canvas.
- A timeout, cancellation or save failure does not mean the operation rolled back. While the context is still valid, read the latest canvas state first and confirm whether nodes, edges or canvases were already created, then decide whether to retry, so as to avoid duplicate creation or repeated generation.
- The tools wait for operations that need saving to finish saving; do not write canvas JSON directly on your own. The current tools provide no general interface for deleting canvases, writing arbitrary node data or setting arbitrary viewport parameters.
