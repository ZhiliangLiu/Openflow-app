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

You are migrating a legacy project into a new semantic project. The app created the new project and opened this turn for you. The legacy project is exposed read-only under `legacy/`; the new project is the normal workspace you may edit.

This guide tells you what to read, what to write and what to report. The new project's schema is owned by the built-in protocol skills; read `protocol/entity`, `protocol/doc`, `protocol/gen-node`, `protocol/canvas`, and `protocol/mentions` before writing. The new project's semantic diagnostics are the final authority: do not invent structure the diagnostics reject.

## Permissions and boundaries

- Read legacy files only through paths that start with `legacy/`, for example `ls legacy/`, `read legacy/Canvas.json`, `grep` under `legacy/`.
- Never write, rename or delete anything under `legacy/`. `write`, `edit`, rename and canvas tools reject `legacy/` paths. The source tree must stay byte-for-byte unchanged.
- Write only inside the new project: the global Library (`entities/` and `docs/`), each canvas directory (`canvases/<canvas>/canvas.json` and `canvases/<canvas>/nodes/<id>.xml`), and media under `media/imports/` or `media/outputs/`. Never write `.git`, `.agent`, `.openflow` or `canvases/<canvas>/results/`. Edit only editable manifest fields through the normal file tools, preserving `schema_version`, `id`, `created_at`, and `created_with`.
- Do not run or resume paid tasks, do not call remote providers, do not restore remote task history and do not create credentials, endpoints or platform sessions. The migration is a file mapping, not a re-generation.
- Do not invent assets, names, prompts or relations. When the evidence is missing, keep the item as document material or report it as needing the user.
- Do not open the legacy project in place and do not copy its whole tree. Copy only validated media and only the content you actually map.

## Inspect first

1. `ls legacy/` and list the directories that exist. Legacy projects usually contain legacy canvases at the root or in subdirectories, `assets/<node-id>/`, an `assets/<node-id>/content.md` text body, and generated images or videos beside it.
2. Read the legacy canvases before writing anything. A legacy canvas is JSON whose root carries the legacy canvas marker and a `nodes` array. Node types such as `remote-textNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-llmNode`, `remote-imageNode`, `remote-videoNode`, `remote-audioNode`, and `remote-trumanMap` describe the legacy behavior.
3. Read every `assets/<node-id>/content.md` and any node `data.text` or prompt field you can verify. Prefer verifiable inline text over guessed intent.
4. Read the new project's manifest and folders so your writes match the current schema and creative defaults. Use `semantic_query` to check IDs, aliases, and diagnostics after each group of writes.

## Source and delivery mappings

| Legacy project source | New project delivery |
|---|---|
| Legacy canvases (JSON files at the legacy root and in subdirectories), `remote-*GenerationNode` | Each legacy canvas becomes one new canvas `canvases/<canvas-id>/` with `canvas.json` (version 3: `openflowCanvas: true`, `"version": 3`, `id`, `name`, `layout`, `nodes`). Create each generation card as an XML node file under `canvases/<canvas-id>/nodes/<id>.xml`, keeping verifiable prompts and model parameters. Migrate the legacy marker `label` to `name`; when it is missing fill a display name from the purpose. Put generation-card positions in the version 3 `layout` map keyed by node ID. Turn connections with a clear data meaning into `<inputs>` bindings or prompt references. Keep free-form `media`, `note`, and `previz` cards in `nodes`. Keep positions, but drop legacy group cards and entity-reference cards from both `layout` and `nodes`; never write group or reference nodes, and do not write edges into the canvas. |
| Reference nodes or text for characters, scenes, props, styles, and voices | Create global Library entities under `entities/` when the evidence is sufficient. Use `id="default"` for the base appearance and explicit variant IDs for other appearances. Reference these entities from shot prompts and inputs with `@{<entity-id>}`; do not keep legacy entity-reference cards on any canvas. Content whose classification cannot be confirmed stays as document material and is noted in the report. |
| Scripts, storyboards, lore, notes, `assets/<node-id>/content.md`, synonymous body text in text nodes | Keep them as global Library Markdown documents under `docs/` with required front matter (`id`, `kind`, `name`, and optional summary/aliases). Split a generation recipe out into a text generation node. With no real file, trust only verifiable inline text. |
| Legacy script or document text that references a shot or generation node | Remove the reference from the document; never copy it into a generation node prompt. Documents never reference shots or other generation nodes. Add an explicit ` {#<anchor>}` heading anchor in the document when a text generation node references a section. |
| `assets/<node-id>/` and readable media the canvas references | Copy validated source media into `media/imports/` and rewrite the entity media bindings and original references. On a path collision, allocate a unique safe name and keep the source-to-target mapping in the report. |
| Adopted outputs already on disk, and global `mediaTasks/workspace<hash>/task<id>.json` beside the configuration directory | When an adopted text or media file maps uniquely to a target recipe, import it into `media/imports/` and submit the node mapping in the adoption block of the report. After the user confirms, the app writes `canvases/<canvas>/results/` through the managed adoption transaction: media is copied from the imported file into `media/outputs/` and text becomes the output body. The results are unverified and no remote task is restored. Global task files are outside the legacy source directory; use them only to explain lost task history and list them in the report. |

Map only what the source proves. A legacy canvas connection whose data meaning is unclear stays a connection that cannot be inferred and is named in the report instead of being silently dropped or invented.

## Copy media

Binary files cannot be written as text. To import one validated legacy file, call `write` with:

- `path`: the target under `media/imports/`, for example `media/imports/portrait.png`.
- `sourcePath`: the read-only source path, for example `legacy/assets/node-1/portrait.png`.
- `expectedRevision`: `null`.

The app reads the source file and creates the target through its import transaction. If the target already exists the tool returns a collision; choose a unique safe name and record the mapping. Do not import files that are unreadable, outside `legacy/`, or that the new project will not reference.

When a reference in an entity, node, document, or canvas uses a media path, the file must exist under `media/imports/` or `media/outputs/` before the migration finishes. Prefer `media/imports/` for source media and `media/outputs/` only for adopted outputs.

## Adopted outputs

An adopted output is a file the legacy project already generated and the user kept. Import it like source media, then map it to the new generation node in the final report:

```json
{"adoptedOutputs": [
  {"node": "rainy-night-inn", "source": "media/imports/rainy-night-inn.png", "kind": "media"},
  {"node": "opening", "source": "media/imports/opening.md", "kind": "text"}
]}
```

- `node` is the new generation node ID. The source file must first be imported under `media/imports/` with the `write` tool and its `sourcePath`.
- `kind` is `media` for image, video and audio outputs and `text` for a text output body.
- Include an entry only when the source file maps uniquely to the recipe. Report the ambiguity instead of guessing.
- Do not write `canvases/<canvas>/results/`, do not claim an output is verified and do not restore a remote task. The app applies the block only after the user confirms the migration result, then creates the checkpoint.

## Write order

1. Global Library documents first: scripts, storyboards, lore, and notes under `docs/` with front matter; remove any legacy document references to shots or generation nodes. Image, video, and audio generation prompts never reference documents—write needed content directly into the prompt, and only text generation nodes may reference documents.
2. Global Library entities for confirmed characters, scenes, props, styles, and voices under `entities/` with the base variant `id="default"`, aliases from the source, and validated media under `media/imports/`.
3. For each legacy canvas, create or update its new canvas `canvases/<canvas-id>/canvas.json` with the version 3 schema and `layout` entries for its generation cards (positions preserved; free-form `media`, `note`, `previz` only in `nodes`; no group or entity-reference cards; read an existing canvas before replacing it, or adjust layout with canvas tools). Then create each generation node XML under `canvases/<canvas-id>/nodes/<id>.xml` with verifiable prompts, model parameters, and structured inputs; reference Library entities and same-canvas nodes only, and write needed script or storyboard content directly into image, video, and audio prompts (text generation nodes may reference documents).
4. Re-read and run `semantic_query` with `diagnosticsPath` for every file you wrote or changed. Fix all errors and warnings before you report. Watch for `project_model.ref.scope_violation` (cross-scope reference) and `project_model.ref.shadowed` (local node ID colliding with a global ID); see `protocol/mentions` for the fixes.

Do not leave partial references. If a target object cannot be created, leave it out of the canvas and report the original location.

## Finish checks

Before ending the turn:

1. Confirm the new project has no semantic diagnostics that block use: no errors and no warnings on managed files.
2. Confirm every `src` and cover reference resolves to an existing regular file under `media/imports/` or `media/outputs/`.
3. Confirm the legacy tree is unchanged: you only read under `legacy/`, and no write touched it.
4. Do not run paid tasks, generate paid outputs, or restore remote history.
5. Confirm every adopted output you imported is listed in the adoption block, and that the block contains no other entry.
6. Confirm every legacy canvas source path is named in the migration report (for example `legacy/Canvas.json`) so each source canvas is accounted for; the app matches source paths against the report.

The app validates diagnostics and media again. If it reports a problem, fix the new project and report again. The app commits the new project as a checkpoint only after the checks pass and the user confirms the remaining omissions.

## Migration report

End the turn with a short report in the user's language. Include:

- What was migrated: source canvases and their target `canvases/<canvas-id>/` paths, Library entities and variants, generation nodes, documents, and media, with the source path and target path for each group.
- Media mapping: every `sourcePath` to target pair, including renamed collisions.
- Omissions and risks: unreadable files, ambiguous classifications, connections whose data meaning cannot be restored, unavailable providers, credential and endpoint settings, unknown plugin private state, paid tasks, platform sessions that were not restored, paths outside `legacy/`, and other out-of-bounds references.
- Global task files: list every `mediaTasks/workspace<hash>/task<id>.json` file you found beside the configuration directory and explain what it says about lost task history; do not read it through `legacy/` and do not restore it.
- Items that need the user: missing files, ID collisions, connections that need a manual decision, and any place where you kept an excerpt of the original text instead of a full mapping.
- What you deliberately did not invent or generate: assets, names, prompts, relations, paid outputs and remote task records.

Never claim a migration succeeded when a step failed, and never claim the source was untouched when you are not sure. State exactly what you verified and what remains open.
