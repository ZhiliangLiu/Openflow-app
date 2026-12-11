# Canvas execution

All operations follow the tools and node schemas actually exposed in the current turn. The project is a semantic project: canvases store layout only; entities, generation nodes and documents are files. When a tool is missing, state what is missing, and do not treat legacy XML, an old database, or hand-written canvas JSON as an alternative execution path.

## Reading and locating

1. `semantic_query` searches entities, documents, generation nodes, media and canvases by name, id, alias or category. `getCanvas({})` returns the active or single canvas; pass `canvasId` with a real path or document id from `semantic_query` when several canvases exist.
2. `read` a source file before editing and keep its revision. `ls` and `find` locate files under `entities/`, `docs/`, `nodes/`, `canvases/` and `media/`.
3. Canvas node details are limited to what `getCanvas` returns: id, type and position. Use `semantic_query` and `read` for content, references and diagnostics.
4. When a query returns a cursor, continue with the same `search` and `category`; do not treat a truncated page as the complete result. For long files, read with `offset` and `limit` and rely on the actual file.

When the project changes underneath the turn, stop using the old paths and ask the user to resend the message. After a canvas edit, call `getCanvas` again before further layout work.

## Canvas creation and archiving

Canvases live under `canvases/`, in subdirectories when the user organizes by stage or episode. The document shape is:

```json
{"openflowCanvas": true, "version": 2, "id": "script", "name": "剧本", "nodes": []}
```

The path and the `id` are independent; the file name is ASCII and the `name` follows the project's content language. Check with `semantic_query` before creating a canvas. Create it with `write` and `expectedRevision: null`, then add nodes with the canvas tools. Rename with `semantic_rename` using `canvas` as the source id, or change `name` with `edit` when the id stays.

Reuse canvases that already exist and are correctly placed; do not build another set for this process. When the user explicitly specifies a directory, follow that structure; do not treat the skill document's `references/` as a project folder.

## Adding and filling nodes

Use the semantic object kinds: `ref`, `media`, `note`, `group` and `trumanmap`. `addCanvasNode` takes `id`, `nodeType`, `x`, `y` and `data`.

| Purpose | Store it in | Then |
| --- | --- | --- |
| Scripts, plans, stage records | Markdown under `docs/` | Mount a `ref` node or a short `note` for the index |
| Same-project image references | Entity variant media or `media/imports/` | Mount a `media` node with `src` |
| Character, scene and prop definitions | Entity XML under `entities/` | Mount a `ref` node with `target` |
| Image/video prompts and parameters | Generation node XML under `nodes/` | Mount a `ref` node with `target` |
| Scene layouts | `scenes/<scene-id>/scene.json` | Mount a `trumanmap` node with `src` |

A generation node is XML. Read an existing node of the same kind before writing one, keep its root id and kind, and write creative overrides as lowercase hyphenated keys such as `aspect-ratio`, `resolution`, `fps` and `language`. Reference project objects with the DSL (`@{root}`, `@{root/member}`, `@{media:path}`) and built-in selectors such as `#name`, `#desc`, `#image`, `#first` and `#last`. Do not invent selectors.

After confirming a write, use `semantic_query` with `diagnosticsPath` to check the file, then `moveCanvasNodes` or `setCanvasViewport` for layout. A local workflow only arranges the nodes in this batch and does not tidy the user's whole canvas.

## Cross-canvas asset reuse

The asset canvas is the single source of the official asset layout; the entity file is the single source of the definition and adopted media.

1. Find the asset entity with `semantic_query` and read its file to get the adopted media path and variant. Record the entity id, variant and media path; workflow asset numbers are textual indexes, not ids.
2. In the episode canvas, add a `ref` node whose target points at the asset entity or variant. Do not copy the entity file, regenerate the same asset, or write the same media twice.
3. Read the entity back and confirm the mounted reference resolves. In the episode index, record "canonical asset name → entity → variant → media path".
4. For external assets, use the app's managed media import first. Do not create an extra global copy unless the user asks for sharing.

The same applies to scripts: official text lives in its document; an episode working note must name the source document and range. Local story changes go back to the official document for confirmation, then update the affected working copies.

## Dependencies and reference order

There is no connection command and no stored edge. A generation node declares structural inputs in its XML `<inputs>`, and prompt references name the media actually used. The canvas draws the line from those dependencies.

- Read the node file and its references, then check diagnostics. Use the reference marker required by the model template and state the media name and purpose in the prompt.
- Do not connect a long script to an image/video prompt in place of a dedicated prompt; write the confirmed segment prompt in the generation node.
- Keep the reference order consistent between `<inputs>` and the prompt. Missing references must not be silently dropped while keeping old numbering; fix the node and re-check diagnostics before the user runs it.
- Media that is not imported or not adopted cannot serve as a ready reference. Waiting for a generated asset does not authorize generation.

## Generation and acceptance

Generation is started from the app's run bar, not from a file tool. Before asking the user to run, show the prompt, model, ratio, resolution, duration, sound and references, and state that charges will be incurred. Follow [generation authorization and status checks](../../workflow/references/methods/canvasAndDelivery.md).

- The task record and candidate takes live under `.openflow/tasks/`; the Git-tracked `results/` holds only adopted results. Do not read or edit these machine directories with file tools.
- A submitted run is not a result. Check the app task state; a visible old output does not prove this run succeeded.
- After completion, read the adopted result and view the media. When the current run failed, keep the previously adopted version, report the specific failure, and do not pass off an old image or video as a new result.
- The agent does not submit or resubmit billable runs on its own.

Report only the levels that have been verified: prompt ready, generating, generated and awaiting review, adopted, clip delivered, or final cut delivered. Without actual compositing and a final-cut file, you cannot claim the whole film is complete.