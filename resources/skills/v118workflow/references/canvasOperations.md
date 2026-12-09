# Canvas execution

All operations follow the tools and node schemas actually exposed in the current turn. The following is the verified usage for the current host; when a tool is missing, state what is missing, and do not treat legacy XML, an old database, or hand-written canvas JSON as an alternative execution path.

## Reading and locating

1. `getCanvas({ include: ["canvases"] })` lists canvases; match the real ID in the project index from the paginated results. IDs relate to file paths, so do not guess an ID from a title; verify the real relative path with file read/list-directory capabilities.
2. Only the currently active canvas bound in this turn can be operated on. To reach another canvas, first `switchCanvas({ canvasId })`, wait for it to save, and use the new ID returned; the `canvasId` of the five read tools is a validation target, and you cannot use it to read an inactive canvas directly.
3. Use `findCanvasNodes` to find existing nodes; when IDs are known, call `getCanvasNodes({ nodeIds, fields: ["label", "data", "outputs", "ports"] })` directly. Node details are limited to 20 at a time; avoid pulling the whole graph.
4. `hasMore/nextCursor` means continue the same query. A node value's `truncated` must be read in segments using the returned `path/nextOffset`; do not treat a truncated script or prompt as the full text. For long text, continue reading with `path: ["outputs", "text", "value"]` and the returned offset, and rely on the actual node output.

After a tool successfully creates or switches a canvas, subsequent calls in this turn are redirected to the returned canvas. When the context becomes invalid because the user manually changes the project, moves files, or reloads, stop using the old ID and ask them to resend the message in the target canvas. After a canvas switch, use the recorded node and task IDs at the next applicable [status check](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status). Verify the status before any retry.

## Canvas creation and archiving

`addCanvas({ name: "剧本" })` creates a blank canvas and switches to it; the current implementation writes it in the **workspace root**. The name has no `.json` suffix and cannot contain path separators; there are no `path/directory` parameters. `renameCanvas` only renames; it cannot move a canvas into a subdirectory, and the ID changes after renaming.

The current built-in workspace tools have read, list-directory, and write-text capabilities, and do not provide a directory move tool coordinated by the canvas host. MCP's raw `workspaceFiles.rename` is also not a file-tree move: a canvas that has been switched away may still be in memory, and directly renaming the file does not synchronize its ID or save instance. **Never bypass the canvas host with raw file moves, shell commands, or directly writing JSON.**

The reliable process:

1. After checking for duplicates, create the blank canvases needed for this stage and record the root-directory file and ID returned by the tool.
2. Show the specific archive list, for example `剧本.json → 画布/剧本.json`, `资产.json → 画布/资产.json`, `第001集.json → 画布/分集/第001集.json`.
3. If this turn really does expose an archiving capability that publicly and explicitly coordinates canvas instances or save state, operate per its schema and verify; when the current built-in tools lack this capability, ask the user to create a directory from the canvas drop-down in the top-left, choose "Move to" from the canvas "More" or right-click menu, then open the target canvas for this stage and reply that it is done. File-tree operations wait for saving and synchronize the canvas path.
4. Re-list the directory, query the canvas list, register the real path and ID after the move, and then write nodes. While placement is unverified, keep initialization incomplete; do not create temporary official content or quietly fall back to the root-directory layout.

Reuse canvases that are already correctly placed; do not build another set for this process. When the user explicitly specifies another directory, record the actual structure; do not treat the skill document's `references/` as a project folder.

## Adding and filling nodes

Call `getCanvas({ include: ["nodeTypes"] })` only when a new node is needed, and take the real type from `availableNodeTypes`; use `addNode({ type, position: { x, y }, label })` to create it and save the returned node ID.

First read the complete function definition with `getNodeTools({ nodeIds: [nodeId] })`, then call `nodeTools({ nodeId, name, args })`. Keep the returned `node:` prefix and fill parameters per that function's schema. Common current capabilities are below; do not assume third-party nodes have these functions:

| Purpose | Function to use after discovery |
| --- | --- |
| Scripts, plans, stage records | Text node `node:setText`; read back via the text output, not by changing the label alone |
| Same-workspace image references | Image asset node `node:setImage`, passing the real workspace `path` and matching `mimeType` |
| Image/video prompts | Corresponding generation node `node:setPrompt` |
| Configuration and model capabilities | `node:getConfig`, `node:setConfig`; re-check the configuration after changes |
| Start and track generation | Image `node:generateImage`, video `node:generateVideo`, status `node:getGenerationStatus`; call only when the node actually provides it |

Native text function parameters are `{ text: "complete text" }`, and prompt function parameters are `{ prompt: "dedicated prompt" }`. The `node:setText` receipt contains no file path; when you need to locate the body file, read the actual `data.textPath`. Query model capabilities through `node:getConfig` of an existing generation node; when generating, still verify the target node's actual configuration. Set `providerId/modelId` in pairs in the configuration; for `mode`, duration, and resolution use values supported by the live receipt, and do not assemble mode names yourself.

After confirming the write result, call `fitCanvas({ nodeIds })` as needed. A local workflow only arranges the nodes in this batch and does not automatically tidy the user's whole canvas; `arrangeCanvas` arranges the whole graph and does not accept a local node range.

## Cross-canvas asset reuse

The asset master canvas is the single source of official definitions and adopted versions. Within an episode, create only material references used for connections:

1. Switch to the asset canvas, read the actual `outputs` of the confirmed asset node, and obtain the workspace path of the adopted image (usually in `outputs.image.value.url`) and its MIME. Record the source canvas path/ID, asset node ID, version, and episodes used; workflow asset numbers are only textual indexes and must not be passed off as real node IDs.
2. Switch back to the target episode and look for existing references to the same source/version. When a new one is needed, add an image asset node, then call `node:setImage({ path, mimeType })` per the actual schema, referencing the same file without regenerating or copying the official definition.
3. Read back the image output of the reference node in this episode and confirm the path corresponds to the selected version. In this episode's text index, record "canonical asset name → asset canvas/source node → this episode's reference node → file path".
4. For external assets, first use the host's public import capability. If importing from the global library via `assetOperator` `import`, use the returned **`workspacePath`** as the node input; the returned `path` is the global library source, and the two must not be mixed up. Do not create an extra global library copy unless the user asks for global sharing.

The same applies to scripts: official text is maintained only in the script master canvas; an episode working snapshot must note the source node, version, and scope. Local story changes should go back to the official script for confirmation, then update the affected working snapshots.

## Connections and reference order

Use `ports` from `getCanvasNodes` to get real ports; `connectNodes({ connections: [{ source, sourceHandle, target, targetHandle }] })` connects only output ports to input ports within this canvas. Read back connections with `getCanvasEdges`; do not reference source nodes across canvases to create edges.

Connect the media actually used in this pass, then verify the target's real input order and write the prompt according to the actual `{{ref N}}` mapping. The order of current native generation nodes can be verified as follows: read all incoming edges of the target and filter by the actual target port; for each edge, read the source node's `outputs[sourceHandle]`, get the reference key with `encodeURIComponent(JSON.stringify([sourceId, sourceHandle]))`, sort by the target's `data.referenceOrder[targetHandle]`, and append unregistered items in incoming-edge order. Different media types share the numbering of this input sequence; items not ready still occupy a slot and block generation.

Use the schema of an order-adjustment capability only when the actual tool provides one; never change only the prompt numbering without changing the actual references. Missing references must not be silently filtered out while continuing to use the old numbering. Story/complete script nodes are for review; do not connect a long script to image/video inputs in place of a dedicated prompt; current generation nodes append the full text of a connected STRING to the prompt.

## Generation and acceptance

Follow [generation authorization and status checks](../../workflow/references/methods/canvasAndDelivery.md) before calling generation or reading a pending job. Use the actual prompt, configuration, reference paths, and order. `node:generateImage` / `node:generateVideo` returning `{ status: "generating" }` only means it started. When a status read is due, use that node's `node:getGenerationStatus`, whose states are `idle/running/succeeded/failed`, returning `outputs` and possibly `error`. After completion, read the real output and view the media. When there is no status function, verify with the actual available output or the interface; do not guess an interface.

Status may belong only to the session after the node was opened this time. After a reload, `idle` does not prove that generation never happened, and the existence of historical output does not prove that this task succeeded; judge from the combination of task status, start/end times, output paths, the current request, and the adoption record. After a timeout, check status first to avoid starting duplicates; on failure, keep the previously adopted version, report the specific failure, and do not pass off an old image or video as a new result.

Report only the levels that have been verified: prompt ready, generating, generated and awaiting review, adopted, clip delivered, or final cut delivered. Without actual compositing and a final-cut file, you cannot claim the whole film is complete.
