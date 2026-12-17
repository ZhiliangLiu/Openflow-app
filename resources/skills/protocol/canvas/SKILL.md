---
name: protocol/canvas
description: 'Openflow V3 pure-view canvas model under canvases/<canvas>/canvas.json: layout entries, free-form nodes, layout tools, and derived generation cards.'
metadata:
  version: "3.0.0"
  displayName: Canvas V3 view protocol
  author: Openflow
---

# Canvas V3 View Protocol (`canvases/<canvas>/canvas.json`)

## Pure-View Constraints

- Root fields: `openflowCanvas: true`, `version: 3`, `id`, `name`, optional `aliases`, `layout`, and `nodes`. No other root fields are allowed.
- Version 2 documents and any document containing a `ref` node are refused.
- `canvases/<canvas>/canvas.json` stores canvas identity, `layout` positions for generation cards, free-form `media`, `note`, and `previz` nodes, and no generation recipes or data.
- One file under `canvases/<canvas>/nodes/*.xml` is one generation card. Generation cards are derived from those node files and paired with `layout` entries keyed by node ID; a node without a layout entry is auto-placed. Stale layout entries are pruned when the canvas is saved.
- Semantic entities, docs, and generation recipes live in `entities/`, `docs/`, and `canvases/<canvas>/nodes/`.
- Viewport belongs to app-local project state and is changed with `setCanvasViewport`, not written to canvas JSON.
- Dependency edges between nodes are projected automatically from XML `<inputs>` and `@{...}` references. Canvas files have no semantic edge list.

## Layout and Node Types

- `layout`: object keyed by node ID; each entry stores `position` (`x`, `y`) plus optional `size` and `collapsed`. Generation cards and free-form nodes are positioned here when stored; `nodes` holds only free-form entries.
- `media` (`Media`): standalone media frame with `data.src` and optional `data.label`.
- `note` (`Note`): canvas-local annotation note in `data.text`.
- `previz` (`Previz`): 3D scene layout node with `data.src` and optional `data.name`.
- Generation nodes (`text-gen`, `image-gen`, `video-gen`, `audio-gen`) are not `nodes` entries: each XML file under `canvases/<canvas>/nodes/` is one generation card. Deleting a card trashes the node file and its results; pasting clones the node file with a new scoped ID and writes a new layout entry.

## Canvas Tools

Use semantic canvas tools instead of hand-editing raw canvas JSON whenever available:

- `getCanvas` — inspect canvas identity, revision, node count, and each generation card or free-form node's ID, type, and position.
- `addCanvasNode` — add a `media`, `note`, or `previz` node. `ref` and `group` are not accepted.
- `updateCanvasNode` — replace one free-form node's `nodeType` and `data`.
- `moveCanvasNodes` — batch reposition nodes or generation cards (creates a layout entry when needed).
- `deleteCanvasNodes` — delete cards: generation nodes are trashed with their results; free-form nodes are removed from the canvas.
- `setCanvasViewport` — adjust viewport position and zoom in app-local project state.
