### Output records

The generation XML stores only the recipe. The result each node currently adopts is stored separately in the Git-tracked `results/`, at most one file per node:

```json
{
  "version": 2,
  "node": "shot02",
  "src": "media/outputs/shot02-7f3a.mp4"
}
```

- A media output is written to `results/<node-id>.json`, with only the fields `version`, `node` and `src`. `node` must equal the file name, and a generation node with the same ID must exist. `src` points to an immutable file under `media/outputs/`.
- A text output is written to `results/<node-id>.md`; the content is the UTF-8 body itself, without front matter, used literally, with no reference scanning. This way a text output can be compared line by line in Git history and needs no JSON escaping.
- Two files of both kinds for the same node, or two records pointing to the same `src`, are diagnosed as `project_model.output_owner_conflict`, listing both sides. To reuse an output legitimately, use a symbolic reference.
- `results/` is managed by the app: agent file tools refuse writes and point to the adopt operation instead; content from external edits and Git restores must pass the same ownership check.
- Input digests, take IDs, candidate takes and run history are written only under `.openflow/tasks/`, associated through the project ID, the node ID and the hash of the output content. Copying a recipe file does not copy outputs. Renaming a node also renames the output record and the ownership of active tasks, without moving physical take files.
- A newly cloned repository has no task records, so an adopted result shows as `UnverifiedOutput`: it can be read as an existing output, the run panel marks it as unverified, and a cascade run includes such unlocked nodes in its plan. Historical digests are not fabricated.

### Canvas data and projection

```json
{
  "openflowCanvas": true,
  "version": 2,
  "id": "main",
  "name": "主画布",
  "aliases": ["Main"],
  "nodes": [
    {
      "id": "c01",
      "type": "ref",
      "position": {
        "x": 10,
        "y": 20
      },
      "data": {
        "target": "linxiao",
        "view": {
          "activeVariant": "elder",
          "collapsed": false
        }
      }
    }
  ]
}
```

The root marker, version, canvas ID, name and node list are required; `aliases` is optional. Node IDs are unique within the canvas, and coordinates are finite numbers. The viewport and zoom are stored in `.openflow/state.json`; zoom is clamped to the range the canvas allows, and a first open uses `(0, 0, 1)`. A node may have `size` and `parentNode`; child coordinates are relative to the group it sits in. Indent with two spaces, keep a fixed object key order, preserve node list order, and do not inline large bodies, binary data or generation configuration. The canvas stores no edges. Node types are a closed set:

| Type | Data |
|---|---|
| `ref` | `target` is any valid symbol address. The optional `view.activeVariant` applies only to an entity root card, and `view.collapsed` defaults to false. Resolution is by ID only; when the target does not exist, the card shows the address. |
| `media` | A project-relative path `src` and an optional label; can be the source of a `media:` reference. |
| `note` | `text` is a Markdown note on the canvas, and its text does not enter the semantic graph. |
| `group` | An optional name and group style. The layout and grouping behavior of the old `canvasGroup` moves here. |
| `trumanmap` | `src` points to `scenes/<scene-id>/scene.json`, with an optional `name`. Scene data is managed by the trumanmap module. |

**Projection edges.** Every line shown on the canvas is computed by `app` from the semantic snapshot and is not written to disk. Lines are aggregated by (root depended on, root consumed, purpose: structural input or prompt), with at most one line per group. When the same symbol is mounted several times, prefer the card whose address matches the reference exactly, then choose the endpoint by canvas node ID order; the consumer end must be a generation node root card; raw media is matched by path. Mapping completes before viewport clipping, so lines do not jump while panning. The user can view the full purpose list from any card. When arranging a layout, `app` passes the projection lines to `canvas` as the basis for layering.

**Drawing and deleting lines.** Dragging from a card to a generation card's input handle opens the role selector, which lists only valid roles; confirming writes `<inputs>` in one transaction. When a single-value role is already taken, the selector explicitly shows 「替换」 (Replace). Deleting a structural-input projection line deletes the corresponding `<ref>`; a prompt projection line cannot be deleted directly, and clicking it jumps to the reference location in the prompt. Pressing Delete on the canvas only unmounts the card; it does not delete the semantic file.

**Renaming.** A rename scans every canvas (including unopened ones) using the latest index and rewrites the affected target addresses and variant view values. When a corrupted canvas cannot be excluded, the rename is blocked and that file is listed.

**Paste.** Within a project, pasting creates a new mount for an existing symbol. Across projects, only plain text and media files are pasted; pasting a `ref` card across projects shows 「引用卡只能在来源项目内解析」 (a reference card can only resolve within its source project) and is rejected (decision 16). Playback, analysis and export for scenes, media and shot analysis stay with their own tools, and analysis results can be saved as media or semantic text. Providers in plugins keep running through the model catalog; canvas node types are not exposed to plugins.

