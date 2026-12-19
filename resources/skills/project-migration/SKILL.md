---
name: project-migration
description: 'Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, v3 canvases and nodes, media import, the migration report, and finish checks.'
metadata:
  version: "1.1.0"
  displayName: Project migration guide
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Project migration guide

You are migrating a legacy project into a new semantic project; the app created the new project and opened this turn for you. The legacy project is read-only under `legacy/`; the new project is the workspace you may edit. Read `protocol/entity`, `protocol/doc`, `protocol/gen-node`, `protocol/canvas` and `protocol/mentions` before writing: the schema is owned by them, and semantic diagnostics are the final authority — do not invent structure they reject.

## Boundaries

- Read legacy files only through `legacy/` paths (`ls legacy/`, `read legacy/Canvas.json`, `grep` under `legacy/`). Never write, rename or delete under `legacy/`; write/edit/rename/canvas tools reject those paths and the source tree must stay byte-for-byte unchanged.
- Write only inside the new project: `entities/`, `docs/`, `canvases/<canvas>/canvas.json`, `canvases/<canvas>/nodes/<id>.xml`, `media/imports/` and `media/outputs/`. Never write `.git`, `.agent`, `.openflow` or `canvases/<canvas>/results/`. Edit only editable manifest fields, preserving `schema_version`, `id`, `created_at` and `created_with`.
- Do not run or resume paid tasks, call remote providers, restore remote task history, or create credentials, endpoints or platform sessions; migration is a file mapping, not re-generation. Do not invent assets, names, prompts or relations; missing evidence stays document material or is reported as needing the user. Do not open the legacy project in place or copy its whole tree; copy only validated media and mapped content.

## Inspect

1. `ls legacy/` and list existing directories. Legacy projects usually contain legacy canvases at the root or in subdirectories, `assets/<node-id>/`, an `assets/<node-id>/content.md` text body, and generated media beside it.
2. Read legacy canvases first: JSON whose root carries the legacy canvas marker and a `nodes` array. Node types such as `remote-textNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-llmNode`, `remote-imageNode`, `remote-videoNode`, `remote-audioNode` and `remote-trumanMap` describe legacy behavior.
3. Read every `assets/<node-id>/content.md`, node `data.text` and verifiable prompt field; prefer verifiable inline text over guessed intent.
4. Read the new project manifest and folders so writes match schema and creative defaults; run `semantic_query` to check IDs, aliases and diagnostics after each group of writes.

## Source and delivery mappings

| Legacy source | New project delivery |
|---|---|
| Legacy canvases (JSON at legacy root/subdirectories) and `remote-*GenerationNode` | Each legacy canvas becomes one `canvases/<canvas-id>/` with `canvas.json` version 3 (`openflowCanvas: true`, `"version": 3`, `id`, `name`, `layout`, `nodes`). Each generation card becomes XML under `canvases/<canvas-id>/nodes/<id>.xml`, keeping verifiable prompts and model parameters; migrate `label` to `name`, filling a name from purpose when missing. Put generation-card positions in version 3 `layout` keyed by node ID. Turn connections with clear data meaning into `<inputs>` bindings or prompt references. Keep free-form `media`, `note` and `previz` in `nodes`. Drop legacy group/entity-reference cards from both `layout` and `nodes`, never write group or reference nodes, and write no edges into the canvas. |
| Reference nodes or text for characters, scenes, props, styles, voices | Create global Library entities under `entities/` when evidence is sufficient: `id="default"` for base appearance, explicit variant IDs for other appearances. Reference them from shot prompts/inputs with `@{<entity-id>}`; never keep legacy entity-reference cards on a canvas. Unconfirmed classification stays document material and is noted in the report. |
| Scripts, storyboards, lore, notes, `assets/<node-id>/content.md`, synonymous body text in text nodes | Keep as global Library Markdown under `docs/` with required front matter (`id`, `kind`, `name`, optional summary/aliases); split a generation recipe into a text generation node. With no real file, trust only verifiable inline text. |
| Legacy script/document text referencing a shot or generation node | Remove the reference from the document; never copy it into a generation node prompt. Documents never reference shots or other generation nodes. Add an explicit ` {#<anchor>}` heading anchor when a text generation node references a section. |
| `assets/<node-id>/` and readable media the canvas references | Copy validated media into `media/imports/` and rewrite entity media bindings and original references; on path collision allocate a unique safe name and keep source-to-target mapping in the report. |
| Adopted outputs on disk and global `mediaTasks/workspace<hash>/task<id>.json` beside the configuration directory | When an adopted text/media file maps uniquely to a target recipe, import it into `media/imports/` and submit the node mapping in the adoption block of the report. After user confirmation the app writes `canvases/<canvas>/results/` through the managed adoption transaction (media copied to `media/outputs/`, text becomes output body); no remote task is restored. Global task files are outside the legacy source directory: use them only to explain lost task history and list them in the report. |

Map only what the source proves. A legacy canvas connection whose data meaning is unclear is named in the report as a connection that cannot be inferred instead of being silently dropped or invented.

## Media and adopted outputs

To import one validated legacy binary, call `write` with `path` under `media/imports/` (for example `media/imports/portrait.png`), `sourcePath` as the read-only source path (for example `legacy/assets/node-1/portrait.png`), and `expectedRevision: null`. The app reads the source and creates the target through its import transaction; an existing target returns a collision, so choose a unique safe name and record the mapping. Do not import unreadable files, files outside `legacy/`, or content the new project will not reference. Every referenced media path must exist under `media/imports/` or `media/outputs/` before migration finishes; prefer `media/imports/` for source media and `media/outputs/` only for adopted outputs.

An adopted output is a file the legacy project already generated and the user kept. Import it like source media, then map it to the new generation node in the final report:

```json
{"adoptedOutputs": [
  {"node": "rainy-night-inn", "source": "media/imports/rainy-night-inn.png", "kind": "media"},
  {"node": "opening", "source": "media/imports/opening.md", "kind": "text"}
]}
```

`node` is the new generation node ID; `source` must first be imported under `media/imports/` with `write` and its `sourcePath`; `kind` is `media` for image/video/audio outputs and `text` for a text output body. Include an entry only when the source maps uniquely to the recipe; report ambiguity instead of guessing. Do not write `canvases/<canvas>/results/`, claim an output is verified, or restore a remote task; the app applies the block only after the user confirms the migration result, then creates the checkpoint.

## Write order and finish checks

1. Write global Library documents under `docs/` with front matter first; remove legacy document references to shots/generation nodes. Image, video and audio generation prompts never reference documents — write needed content into the prompt; only text generation nodes may reference documents.
2. Write global Library entities under `entities/` with base variant `id="default"`, source aliases and validated media under `media/imports/`.
3. For each legacy canvas create/update `canvases/<canvas-id>/canvas.json` with version 3 schema and `layout` entries for generation cards (positions preserved; only free-form `media`, `note`, `previz` in `nodes`; no group/entity-reference cards; read an existing canvas before replacing it or adjust layout with canvas tools), then create each generation node XML under `canvases/<canvas-id>/nodes/<id>.xml` with verifiable prompts, model parameters and structured inputs referencing only Library entities and same-canvas nodes.
4. Re-read and run `semantic_query` with `diagnosticsPath` for every file written or changed; fix all errors and warnings before reporting. Watch for `project_model.ref.scope_violation` (cross-scope reference) and `project_model.ref.shadowed` (local node ID colliding with a global ID); see `protocol/mentions`. Leave no partial references: if a target cannot be created, leave it out of the canvas and report its original location.

Before ending the turn, confirm: no semantic errors/warnings on managed files; every `src` and cover reference resolves to an existing regular file under `media/imports/` or `media/outputs/`; the legacy tree is unchanged; no paid tasks, generated outputs or restored remote history occurred; every imported adopted output is listed in the adoption block and nothing else; every legacy canvas source path is named in the migration report (for example `legacy/Canvas.json`) so the app matches source paths. The app revalidates diagnostics/media and commits the new project as a checkpoint only after checks pass and the user confirms remaining omissions.

## Migration report

End with a short report in the user's language covering: what was migrated (source canvases to `canvases/<canvas-id>/`, Library entities/variants, generation nodes, documents and media, with source and target paths per group); media mapping including renamed collisions; omissions and risks (unreadable files, ambiguous classifications, connections whose meaning cannot be restored, unavailable providers, credential/endpoint settings, unknown plugin state, paid tasks, unrestored platform sessions, paths outside `legacy/`, other out-of-bounds references); every global `mediaTasks/workspace<hash>/task<id>.json` found beside the configuration directory and what it says about lost task history (never read through `legacy/` or restore it); items needing the user (missing files, ID collisions, manual connections, places where an excerpt was kept instead of a full mapping); and what you deliberately did not invent or generate (assets, names, prompts, relations, paid outputs, remote records). Never claim a migration succeeded when a step failed, and never claim the source was untouched when unsure; state exactly what you verified and what remains open.
