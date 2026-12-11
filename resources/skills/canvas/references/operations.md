# Canvas operations

The notation below means "tool name (argument object)". Call the tool directly without wrapping it in another layer. Canvas calls are scoped to the current project and run.

## Querying the project

| Tool | Behavior |
|---|---|
| `semantic_query` | Queries the semantic index. `search` matches names, ids and aliases; `category` restricts to `project`, `entity`, `variant`, `media`, `generation_node`, `document`, `section` or `time_marker`; `target` resolves one braced address such as `@{linxiao}`; `suggestIdFor` proposes an id for a new display name; `diagnosticsPath` lists diagnostics for one file. `limit` defaults to 20 and is capped at 50. Pass the previous `cursor` to continue. |
| `read` | Reads a text file and returns its revision. Use `offset` and `limit` for long files and keep the revision for a later `edit`. |
| `ls` | Lists one directory. |
| `find` | Finds files by path substring below a directory. |
| `grep` | Searches text files for a substring; `ignoreCase` is optional. |
| `getCanvas` | Returns the resolved canvas path, revision, id, name and the `nodes` with id, type and position. `canvasId` accepts a canvas path or document id; omit it for the last or single canvas. |

Project sources live in `entities/`, `docs/`, `nodes/`, `canvases/` and `results/`. Media lives in `media/`. Never read or write `.git/`, `.agent/`, `.openflow/` or `results/` with the file tools; the app owns those directories.

Search with `semantic_query` before inventing an id. References use the project DSL: `@{root}`, `@{root/member}` and `@{media:path}`, with built-in selectors such as `#name`, `#desc`, `#summary`, `#image`, `#first` and `#last`.

## Canvas management

A canvas is a JSON file under `canvases/`. The semantic document has this shape:

```json
{"openflowCanvas": true, "version": 2, "id": "main", "name": "Main", "nodes": []}
```

The path and the `id` are independent: `canvases/episode-1.json` may have `id` `episode-1`. Query `semantic_query` for existing documents and canvases before creating one. Create a canvas by writing its file with `write` and `expectedRevision: null`, then add nodes with the canvas tools. Rename a canvas with `semantic_rename` using `canvas` as the source id, or update its `name` field with `edit` when the id stays the same.

Canvas tools resolve `canvasId` in this order: an explicit path or id, the canvas bound to the run, the last open canvas, then the single existing canvas. Do not guess a canvas id; call `getCanvas` and use the returned value.

## Nodes and layout

| Tool | Arguments | Behavior |
|---|---|---|
| `addCanvasNode` | `id`, `nodeType`, `x`, `y`, `data` | Adds one node. `nodeType` is `ref`, `media`, `note`, `group` or `trumanmap`. `ref` data needs `target`; `media` needs `src` and accepts `label`; `note` needs `text`; `group` accepts `name` and `style`; `trumanmap` needs `src` and accepts `name`. |
| `updateCanvasNode` | `id`, `nodeType`, `data` | Replaces the data of an existing node. |
| `moveCanvasNodes` | `moves` | Each entry is `{id, x, y}`. |
| `deleteCanvasNodes` | `ids` | Deletes the listed nodes. |
| `setCanvasViewport` | `x`, `y`, `zoom` | Saves the viewport in local project state without touching Git. |

Node ids are stable strings inside the canvas file. Reuse an existing node when the user means the same object; add a new node only when the request needs another copy. A reference node points at exactly one braced target. There are no stored edges: displayed lines come from semantic dependencies, and dragging a line changes the referenced object's `<inputs>`, not the canvas.

## Editing project sources

1. `semantic_query` to find the object and its file.
2. `read` the file. Keep `revision` from the result.
3. `edit` replaces one exact unique text span and requires `expectedRevision`. `write` replaces or creates a whole file; pass `expectedRevision: null` only for a new file.
4. Run `semantic_query` with `diagnosticsPath` for the changed file. Fix errors before continuing.

Use `semantic_rename` for an id change: pass `from` (a symbol id or braced target) and `to` (the new ASCII id). It renames the definition file and every reference in one transaction. When a hand edit changed a root id and left references broken, pass `repairLast: {path, revision}` to repair only the last edited file. After any rename, check diagnostics across the project.

A conflict response means the file changed after you read it. Read it again; never retry the same revision.

## Common tasks

### Find an object and read its text

```
semantic_query({"search": "G51", "limit": 20})
read({"path": "docs/episode-1.md"})
```

### Add a note to the canvas

```
getCanvas({})
addCanvasNode({"id": "note-1", "nodeType": "note", "x": 120, "y": 160, "data": {"text": "Opening beat"}})
```

### Mount a project object

```
semantic_query({"search": "林霄"})
addCanvasNode({"id": "ref-1", "nodeType": "ref", "x": 240, "y": 160, "data": {"target": "@{linxiao}"}})
```

### Place media

```
ls({"path": "media/imports"})
addCanvasNode({"id": "media-1", "nodeType": "media", "x": 480, "y": 160, "data": {"src": "media/imports/portrait.png", "label": "正面照"}})
```

### Check the result

```
getCanvas({})
semantic_query({"diagnosticsPath": "docs/episode-1.md"})
```

## Failures

- Missing canvas or symbol: query again with a shorter search and use the returned path or id.
- Invalid reference: check the DSL syntax, the root id and the selector. `#` selectors are built in; do not invent members.
- Revision conflict: read the file again and rebuild the edit.
- Protected path: write project sources only; the app owns `.git/`, `.agent/`, `.openflow/`, `results/` and the manifest fields it maintains.
- Unknown node type: use `ref`, `media`, `note`, `group` or `trumanmap`. There is no connection command and no node-private function namespace.