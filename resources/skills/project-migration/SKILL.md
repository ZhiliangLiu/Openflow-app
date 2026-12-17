---
name: project-migration
description: 'Migrate a legacy Openflow project into a new semantic project during a supervised migration turn. Use it when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read a legacy directory and write a new project. It covers the read-only source mount, the source and delivery mappings, media import, the migration report and the finish checks.'
metadata:
  version: "1.0.0"
  displayName: Project migration guide
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Project migration guide

You are migrating an old Openflow project into a new semantic project. The app created the new project and opened this turn for you. The legacy project is mounted read-only at `legacy/`; the new project is the normal workspace you may edit.

This guide tells you what to read, what to write and what to report. It does not replace the new project's schema: the new project's semantic diagnostics are the final authority. Do not invent structure that the diagnostics reject.

## Permissions and boundaries

- Read legacy files only through paths that start with `legacy/`, for example `ls legacy/`, `read legacy/canvas1.json`, `grep` under `legacy/`.
- Never write, rename or delete anything under `legacy/`. Write, edit, rename and canvas tools reject the mount. The source tree must stay byte-for-byte unchanged.
- Write only inside the new project: `entities/`, `canvases/<canvas>/nodes/`, `docs/`, `canvases/`, `media/imports/`, `media/outputs/` and the manifest through the normal field tools. Never write `.git`, `.agent`, `.openflow` or `canvases/<canvas>/results/`.
- Do not run or resume paid tasks, do not call remote providers, do not restore remote task history and do not create credentials, endpoints or platform sessions. The migration is a file mapping, not a re-generation.
- Do not invent assets, names, prompts or relations. When the evidence is missing, keep the item as doc material or report it as needing the user.
- Do not open the legacy project in place and do not copy its whole tree. Copy only validated media and only the content you actually map.

## Inspect first

1. `ls legacy/` and then list the directories that exist. Legacy projects usually contain canvas JSON at the root or in subdirectories, `assets/<node-id>/`, an `assets/<node-id>/content.md` text body, and generated images or videos beside it.
2. Read the canvases before writing anything. A legacy canvas is JSON whose root has `"toonflowCanvas": true` and a `nodes` array. Node `type` values such as `remote-textNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-llmNode`, `remote-imageNode`, `remote-videoNode`, `remote-audioNode` and `remote-trumanMap` describe the old behavior.
3. Read every `assets/<node-id>/content.md` and any node `data.text` or prompt field you can verify. Prefer verifiable inline text over guessed intent.
4. Read the new project's manifest and folders so your writes match the current schema and creative defaults. Use `semantic_query` to check ids, aliases and diagnostics after each group of writes.

## Source and delivery mappings

| Legacy project source | New project delivery |
|---|---|
| `canvases/*.json`, canvases in the legacy root and subdirectories, `remote-*GenerationNode` | Create generation nodes with explainable recipes, keeping the verifiable prompt and model parameters. Migrate the legacy marker `label` to `name`; when it is missing, fill a display name from the purpose. Turn connections with a clear data meaning into structured inputs or prompt references. Recreate the canvas layout in version 3 `layout` entries for generation cards and free-form `media`, `note` and `previz` nodes; keep positions and grouping. One generation node XML file under `canvases/<canvas>/nodes/` is one card; do not write `ref` or `group` nodes. |
| Reference nodes or text for characters, scenes and props | Create entities when the evidence is sufficient. Use `id="default"` for the base appearance and explicit variant IDs for other appearances. Keep classification that cannot be confirmed as doc material and note it in the report. |
| `assets/<node-id>/content.md`, synonymous body text in text nodes | Keep scripts, storyboards, lore and notes as Markdown docs with front matter. Split a generation recipe out into a text generation node. With no real file, trust only verifiable inline text. |
| `assets/<node-id>/` and readable media the canvas references | Copy the validated source media into `media/imports/` and rewrite the media bindings and original references. On a path collision, allocate a unique safe name and keep the source-to-target mapping in the report. |
| Adopted outputs already on disk, and global `mediaTasks/workspace<hash>/task<id>.json` beside the config directory | When an adopted text or media file maps uniquely to a target recipe, import it into `media/imports/` and submit the node mapping in the adoption block of the report. After the user confirms, the app writes `canvases/<canvas>/results/` through the managed adoption transaction: media is copied from the imported file into `media/outputs/` and text becomes the output body. The results are unverified and no remote task is restored. Global task files are outside the legacy mount; use them only to explain lost task history and list them in the report. |

Map only what the source proves. An old canvas edge whose data meaning is unclear stays a connection that cannot be inferred and is named in the report instead of being silently dropped or invented.

## Copy media

Binary files cannot be written as text. To import one validated legacy file, call `write` with:

- `path`: the target under `media/imports/`, for example `media/imports/portrait.png`.
- `sourcePath`: the read-only source path, for example `legacy/assets/node-1/portrait.png`.
- `expectedRevision`: `null`.

The app reads the source file and creates the target through its import transaction. If the target already exists the tool returns a collision; choose a unique safe name and record the mapping. Do not import files that are unreadable, outside the mount, or that the new project will not reference.

When a reference in an entity, node, doc or canvas uses a media path, the file must exist under `media/imports/` or `media/outputs/` before the migration finishes. Prefer `media/imports/` for source media and `media/outputs/` only for adopted outputs.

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

1. Docs first when the project needs a script or lore file that entities and nodes will reference.
2. Entities for confirmed characters, scenes and props, with the base variant `id="default"` and aliases from the source.
3. Generation nodes with verifiable prompts, model parameters and structured inputs.
4. Canvases last, creating the new generation nodes and layout entries while preserving the source layout and grouping.
5. Re-read and run `semantic_query` with `diagnosticsPath` for every file you wrote or changed. Fix errors and warnings before you report.

Do not leave partial references. If a target object cannot be created, leave it out of the canvas and report the original location.

## Finish checks

Before ending the turn:

1. Confirm the new project has no semantic diagnostics that block use: no errors and no warnings on managed files.
2. Confirm every `src` and cover reference resolves to an existing regular file under `media/imports/` or `media/outputs/`.
3. Confirm the legacy tree is unchanged: you only read under `legacy/`, and no write touched it.
4. Confirm you did not run paid tasks, generate paid outputs or restore remote history.
5. Confirm every adopted output you imported is listed in the adoption block, and that the block contains no other entry.

The app validates diagnostics and media again. If it reports a problem, fix the new project and report again. The app commits the new project as a checkpoint only after the checks pass and the user confirms the remaining omissions.

## Migration report

End the turn with a short report in the user's language. Include:

- What was migrated: canvases, entities, variants, nodes, docs, canvases and media, with the source path and the target path for each group.
- Media mapping: every `sourcePath` to target pair, including renamed collisions.
- Omissions and risks: unreadable files, ambiguous classifications, connections whose data meaning cannot be restored, unavailable providers, credential and endpoint settings, unknown plugin private state, paid tasks, platform sessions that were not restored, paths outside the legacy mount and other out-of-bounds references.
- Global task files: list every `mediaTasks/workspace<hash>/task<id>.json` file you found beside the configuration directory and explain what it says about lost task history; do not read it through the legacy mount and do not restore it.
- Items that need the user: missing files, id collisions, connections that need a manual decision, and any place where you kept an excerpt of the original text instead of a full mapping.
- What you deliberately did not invent or generate: assets, names, prompts, relations, paid outputs and remote task records.

Never claim a migration succeeded when a step failed, and never claim the source was untouched when you are not sure. State exactly what you verified and what remains open.