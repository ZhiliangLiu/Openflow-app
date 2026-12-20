---
name: project-migration
description: 'Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, V3 canvases and nodes, media import, the migration report, and finish checks.'
metadata:
  version: "1.1.0"
  displayName: Project migration guide
  author: Openflow
---

# Project migration guide

You are migrating a legacy project into a new semantic project; the app created the new project and opened this turn for you. The legacy project is read-only under `legacy/`; the new project is the workspace you may edit. Read `protocol/entity`, `protocol/doc`, `protocol/gen-node`, `protocol/canvas` and `protocol/mentions` before writing: the schema is owned by them, and semantic diagnostics are the final authority — do not invent structure they reject.

## Boundaries

- Read legacy files only through `legacy/` paths (`ls legacy/`, `read legacy/Canvas.json`, `grep` under `legacy/`). Never write, rename or delete under `legacy/`; write/edit/rename/canvas tools reject those paths and the source tree must stay byte-for-byte unchanged.
- Write only inside the new project: `entities/`, `docs/`, `canvases/<canvas>/canvas.json`, `canvases/<canvas>/nodes/<id>.xml`, `media/imports/`, and editable fields of `openflow.toml`. Never write `.git`, `.agent`, `.openflow`, `media/outputs/` (app-owned), or `canvases/<canvas>/results/`. Preserve the app-owned manifest fields (`schema_version`, `id`, `created_at` and `created_with`).
- Do not run or resume paid tasks, call remote providers, restore remote task history, or create credentials, endpoints or platform sessions; migration is a file mapping, not re-generation.
- Do not invent assets, names, prompts or relations; missing evidence stays document material or is reported as needing the user. Do not open the legacy project in place or copy its whole tree; copy only validated media and mapped content.

## Inspect

1. `ls legacy/` and list existing directories. Legacy projects usually contain legacy canvases at the root or in subdirectories, `assets/<node-id>/`, an `assets/<node-id>/content.md` text body, and generated media beside it.
2. Read legacy canvases first: JSON whose root carries the legacy canvas marker and a `nodes` array. Node types such as `remote-textNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-llmNode`, `remote-imageNode`, `remote-videoNode`, `remote-audioNode` and `remote-trumanMap` describe legacy behavior.
3. Read every `assets/<node-id>/content.md`, node `data.text` and verifiable prompt field; prefer verifiable inline text over guessed intent.
4. Read the new project manifest and folders so writes match schema and creative defaults; run `semantic_query` to check IDs, aliases and diagnostics after each group of writes.

## Source and delivery mappings

| Legacy source | New project delivery |
|---|---|
| Legacy canvases (JSON at legacy root/subdirectories) and `remote-*GenerationNode` | Convert each legacy canvas to one `canvases/<canvas-id>/` with a V3 `canvas.json` per `protocol/canvas`. Put each generation card in `nodes/<id>.xml`, keeping verifiable prompts and model parameters, and migrate `label` to `name` (fill from purpose when missing). Preserve generation-card positions in V3 `layout`; turn connections with clear meaning into `<inputs>` bindings or prompt references; keep free-form `media`, `note` and `previz` in `nodes`; drop group/entity-reference cards from both `layout` and `nodes`, and write no edges. |
| Reference nodes or text for characters, scenes, props, styles, voices | Create global Library entities under `entities/` per `protocol/entity` and `protocol/mentions` when evidence is sufficient, with a default base variant and explicit variant IDs for other appearances; reference them from shot prompts/inputs instead of keeping legacy entity-reference cards on a canvas. Unconfirmed classification stays document material and is noted in the report. |
| Scripts, storyboards, lore, notes, `assets/<node-id>/content.md`, synonymous body text in text nodes | Keep as global Library Markdown under `docs/` with required front matter per `protocol/doc`; split a generation recipe into a text generation node. With no real file, trust only verifiable inline text. |
| Legacy script/document text referencing a shot or generation node | Remove the reference from the document; never copy it into a generation node prompt. Documents never reference shots or other generation nodes. Add an explicit ` {#<anchor>}` heading anchor when a text generation node references a section. |
| `assets/<node-id>/` and readable media the canvas references | Copy validated media into `media/imports/` and rewrite entity media bindings and original references; on path collision allocate a unique safe name and keep source-to-target mapping in the report. |
| Adopted outputs on disk, and for external agents or user-provided copies global `mediaTasks/workspace<hash>/task<id>.json` beside the configuration directory | When an adopted text/media file maps uniquely to a target recipe, import it into `media/imports/` and submit the node mapping in the adoption block of the report. After user confirmation the app writes `canvases/<canvas>/results/` through the managed adoption transaction (media copied to `media/outputs/`, text becomes output body); no remote task is restored. |

Map only what the source proves. A legacy canvas connection whose data meaning is unclear is named in the report as a connection that cannot be inferred instead of being silently dropped or invented.

In-app migration sessions are sandboxed to the new project and `legacy/` and cannot read beside the global configuration directory; only an external agent or a user-provided copy can inspect global `mediaTasks/...` files. Use any found task files only to explain lost task history and list them in the report.

## Media and adopted outputs

To import one validated legacy binary, call `write` with `path` under `media/imports/` (for example `media/imports/portrait.png`), `sourcePath` under `legacy/assets/` or `legacy/media/` (for example `legacy/assets/node-1/portrait.png`), and `expectedRevision: null`. `write` with `sourcePath` reads only from `legacy/assets/` or `legacy/media/` and writes only under `media/imports/`; the app populates `media/outputs/` itself when applying `adoptedOutputs`.

The app creates the target through its import transaction; an existing target returns a collision, so choose a unique safe name and record the mapping. Do not import unreadable files, files outside `legacy/assets/` or `legacy/media/`, or content the new project will not reference. Every referenced media path must resolve under `media/imports/` or, for adopted outputs after the app applies the block, `media/outputs/`.

An adopted output is a file the legacy project already generated and the user kept. Import it like source media, then map it to the new generation node in the final report:

```json
{"adoptedOutputs": [
  {"node": "rainy-night-inn", "source": "media/imports/rainy-night-inn.png", "kind": "media"},
  {"node": "opening", "source": "media/imports/opening.md", "kind": "text"}
]}
```

`node` is the new generation node ID; `source` must first be imported under `media/imports/` with `write` and its `sourcePath`; `kind` is `media` for image/video/audio outputs and `text` for a text output body. Include an entry only when the source maps uniquely to the recipe; report ambiguity instead of guessing.

Do not write `canvases/<canvas>/results/`, claim an output is verified, or restore a remote task; the app applies the block only after the user confirms the migration result, then creates the checkpoint.

## Write order and finish checks

1. Write global Library documents under `docs/` with front matter per `protocol/doc` first; remove legacy document references to shots/generation nodes. Media prompts never reference documents — write needed content into the prompt; only text generation nodes may reference documents.
2. Write global Library entities under `entities/` per `protocol/entity` with a default base variant, source aliases and validated media under `media/imports/`.
3. For each legacy canvas create/update `canvases/<canvas-id>/canvas.json` as V3 per `protocol/canvas`, preserving generation-card positions in `layout`, keeping only free-form nodes, and dropping group/entity-reference cards and edges; read an existing canvas before replacing it or adjust layout with canvas tools.
   - Then create each generation node XML under `canvases/<canvas-id>/nodes/<id>.xml` per `protocol/gen-node` with verifiable prompts, model parameters and structured inputs referencing only Library entities and same-canvas nodes.
4. Re-read and run `semantic_query` with `diagnosticsPath` for every file written or changed; fix all errors and warnings before reporting. Watch for `project_model.ref.scope_violation` (cross-scope reference) and `project_model.ref.shadowed` (local node ID colliding with a global ID); see `protocol/mentions`.
   - Leave no partial references: if a target cannot be created, leave it out of the canvas and report its original location.

Before ending the turn, confirm:

- no semantic errors/warnings on managed files;
- every `src` and cover reference resolves to an existing regular file under `media/imports/` or `media/outputs/`;
- the legacy tree is unchanged;
- no paid tasks, generated outputs or restored remote history occurred;
- every imported adopted output is listed in the adoption block and nothing else;
- every legacy canvas source path is named in the migration report (for example `legacy/Canvas.json`) so the app matches source paths.

The app revalidates diagnostics/media and commits the new project as a checkpoint only after checks pass and the user confirms remaining omissions.

## Migration report

End with a short report in the user's language:

- **Migrated:** source canvases to `canvases/<canvas-id>/`, Library entities/variants, generation nodes, documents and media, with source and target paths per group.
- **Media mapping:** renamed collisions included.
- **Omissions and risks:** unreadable files, ambiguous classifications, connections whose meaning cannot be restored, unavailable providers, credential/endpoint settings, unknown plugin state, paid tasks, unrestored platform sessions, paths outside `legacy/`, and other out-of-bounds references.
- **Lost task history:** any external-agent or user-provided global `mediaTasks/workspace<hash>/task<id>.json` found beside the configuration directory and what it says; in-app sessions cannot read that directory and never read it through `legacy/` or restore it.
- **Needs the user:** missing files, ID collisions, manual connections, places where an excerpt was kept instead of a full mapping.
- **Deliberately not invented or generated:** assets, names, prompts, relations, paid outputs, remote records.

Never claim a migration succeeded when a step failed, and never claim the source was untouched when unsure; state exactly what you verified and what remains open.
