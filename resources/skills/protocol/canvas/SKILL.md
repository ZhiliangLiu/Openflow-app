---
name: protocol/canvas
description: 'Openflow V3 pure-view canvas model under canvases/<canvas>/canvas.json: node types, layout tools, and separation from semantic data.'
metadata:
  version: "2.0.0"
  displayName: Canvas V2 view protocol
  author: Openflow
---

# Canvas V2 View Protocol (`canvases/<canvas>/canvas.json`)

## Pure-View Constraints

- Root fields: `openflowCanvas: true`, `version: 2`, `id`, `name`, optional `aliases`, and `nodes`. No other root fields are allowed.
- `canvases/<canvas>/canvas.json` stores canvas identity and node layout only.
- Semantic entities, docs, and generation recipes live in `entities/`, `docs/`, and `canvases/<canvas>/nodes/`.
- Viewport belongs to app-local project state and is changed with `setCanvasViewport`, not written to canvas JSON.
- Dependency edges between semantic nodes are projected automatically from XML `<inputs>` and `@{...}` references. Canvas files have no semantic edge list.

## Canvas Node Types

- `ref` (`Reference`): mounts a semantic symbol by `data.target` (e.g. `linxiao`, `shot01`); optional `data.view.activeVariant` and `data.view.collapsed`.
- `media` (`Media`): standalone media frame with `data.src` and optional `data.label`.
- `note` (`Note`): canvas-local annotation note in `data.text`.
- `group` (`Group`): visual layout container with optional `data.name` and `data.style`.
- `previz` (`Previz`): 3D scene layout node with `data.src` and optional `data.name`.

## Canvas Tools

Use semantic canvas tools instead of hand-editing raw canvas JSON whenever available:

- `getCanvas` — inspect canvas identity, revision, node count, and each node's ID, type, and position.
- `addCanvasNode` — mount a `ref`, `media`, `note`, `group`, or `previz` node.
- `updateCanvasNode` — replace one node's `nodeType` and `data`.
- `moveCanvasNodes` — batch reposition nodes.
- `deleteCanvasNodes` — remove view nodes from canvas without deleting underlying semantic files.
- `setCanvasViewport` — adjust viewport position and zoom in app-local project state.
