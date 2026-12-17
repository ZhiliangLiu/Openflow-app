---
name: protocol/canvas
description: 'Openflow V3 pure-view canvas under canvases/<canvas>/canvas.json: layout entries, free-form nodes, canvas tools, and derived generation cards.'
metadata:
  version: "3.1.0"
  displayName: Canvas V3 view protocol
  author: Openflow
---

# Canvas V3 View Protocol (`canvases/<canvas>/canvas.json`)

One canvas is one production unit (for example one episode or sequence). Its directory contains `canvas.json` (identity, layout, free-form nodes), `nodes/<id>.xml` (one generation card per node), and `results/` (adopted outputs managed by the app).

Global Library objects live in `entities/**/*.xml` and `docs/**/*.md`; they are visible from every canvas and are never copied onto a canvas as cards. A global entity used by a canvas generation node appears automatically in that canvas's derived reference rail; document references in text generation nodes expand into the prompt and do not add rail cards.

## Pure-view document

`canvas.json` is version 3 only. Root fields: required `openflowCanvas: true`, `version: 3`, `id`, `name`, `layout`, and `nodes`; optional `aliases`. No other root fields are allowed. Version 2 documents and documents containing `group`, `ref`, or `parentNode` are refused.

- `layout` is an object keyed by node ID. Each entry stores `position` (`x`, `y`), optional `size` (`width`, `height`), and optional `collapsed`. Layout entries position generation cards.
- `nodes` is an array of free-form canvas nodes only; each stores `id`, `type`, `position`, optional `size`, and `data`.
  - `media`: `data.src` (project media path), optional `data.label`.
  - `note`: `data.text` (canvas-local Markdown; not part of the semantic graph).
  - `previz`: `data.src` (`scenes/<scene-id>/scene.json`), optional `data.name`.
- Node IDs are unique across `layout` and `nodes`. The canvas stores no edges, viewport, selection, or generation recipes.
- One XML file `nodes/<id>.xml` is one generation card, derived from its semantic node and paired with the `layout` entry keyed by the same ID. A generation node without a layout entry is auto-placed. Stale layout entries are ignored by projection and pruned when the canvas is saved.
- Creating a generation node writes its XML file; it appears as a card automatically, and moving it creates or updates its layout entry. Deleting a generation card trashes the node file and its results; deleting a free-form card removes it from `nodes`. Pasting a generation card clones the node file with a new scoped ID and layout entry. A node ID rename updates layout keys in every canvas that stores the node.
- Viewport is app-local project state, not canvas JSON. Dependency lines for entities and upstream nodes are projected from node XML `<inputs>` and prompt `@{...}` references; document references in text generation nodes expand into the prompt and have no projection line. See [protocol/mentions](../mentions/SKILL.md) and [protocol/gen-node](../gen-node/SKILL.md).

## Canvas tools

Prefer these semantic tools over hand-editing raw canvas JSON; the canvas file has no `ref` or `group` cards:

- `getCanvas` — takes optional `canvasId`; returns the canvas `path`, `revision`, identity, `nodeCount`, and `nodes` (id, type, x, y). Type `generation` marks derived generation cards.
- `addCanvasNode` — adds one free-form card: required `id`, `nodeType` (`media`, `note`, or `previz`), and `data`; optional `canvasId`, `x`, `y`. Generation nodes are not accepted.
- `updateCanvasNode` — replaces the `data` of an existing free-form card: required `id`, `nodeType` (must match the existing node type), and `data`; optional `canvasId`.
- `moveCanvasNodes` — takes `moves` (`[{id, x, y}]`) and optional `canvasId`; repositions free-form cards or generation cards, creating a layout entry for a generation card when needed.
- `deleteCanvasNodes` — takes `ids` and optional `canvasId`; generation nodes are trashed with their results, free-form cards are removed from the canvas.
- `setCanvasViewport` — takes `x`, `y`, `zoom` and optional `canvasId`; updates app-local canvas state.

`canvasId` selects a canvas by canvas ID or path; when omitted the app uses the open/default canvas.
