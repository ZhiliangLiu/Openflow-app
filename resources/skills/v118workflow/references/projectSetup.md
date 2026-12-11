# Project initialization and archiving

Input is the user's goal, an existing novel/story/script, the current project, and the canvas directory. Output is written to the single script canvas; this step confirms project scope and destination, and does not generate story or media.

## Confirming production scope

Read actual files and existing canvases first, and fill in only the project name, target episode count, episodes handled in this pass, per-episode duration, source range, aspect ratio, story genre, and art style that are not yet clear. Source chapters must exist; "chapters 1–10" cannot be executed directly on an input with only 8 chapters. When the user does not know how to split episodes, read the source summary first and offer a grounded plan to choose from.

Confirm paid beats only when the user plans a commercial short drama; write "not applicable" for other projects. 150 Chinese characters per minute is a rough estimate from legacy script planning, not a duration guarantee; shooting storyboards still need retiming against dialogue, pauses, and action. For an existing script, check only its scope, completeness, and final-draft status; do not force additional adaptation writing.

For image/video models, record the user's existing choices first; before the first generation, check the current node's actual capabilities and confirm parameters, without presupposing a vendor or forcing Seedance. When only a script or assets are needed, do not start later irrelevant production stages.

## Choosing the knowledge this project will use

Read the selection guidance and entries that match the user's intent in [Narrative genres](knowledge/narrativeGenres.md) and [Art styles](knowledge/visualStyles.md). The legacy version treated them as a directing manual and an art manual respectively; this skill still records them separately: narrative genre governs information release, pacing, performance, and shot purpose; art style governs form, material, color, light, and motion texture.

When a genre or reference image is already specified, use it and do not ask the user to pick from presets again. When a recommendation is needed, use a concrete scene from the source to explain why, for example suspense using partial information and traceable clues, or clay using handmade texture and weighty stop-start motion; propose a main genre/main style and necessary auxiliary directions, and wait for user confirmation. For a custom genre or style, use the closest general method and state the deviations; do not falsely claim the legacy library has that preset.

Save in "project configuration": `narrative genre and corresponding knowledge entries / art style and corresponding knowledge entries / actual key points adopted / user-defined overrides / inapplicable legacy template restrictions`. Later stages read these decisions, then take the specific methods needed for the current stage from the knowledge files; choosing a style is not authorization to redesign the appearance of existing assets.

## Setting up the canvas directory

Read [Canvas execution](canvasOperations.md) first, and query existing canvases and folders with `semantic_query`, `ls` and `getCanvas`. Defaults are `canvases/script.json` and `canvases/assets.json`; episode canvases go in `canvases/episodes/001.json` according to actual progress, and not all episodes are pre-created.

- Reuse existing canvases with the correct purpose; read a canvas before changing it and do not overwrite it.
- For a first project, create two blank canvases, script and assets; if this pass only does the script, the asset canvas can be created at the asset stage. Create each with `write` and `expectedRevision: null`, then add only the nodes that stage needs.
- Keep the document id stable and use a short ASCII id even when the display name is Chinese. A canvas path and its id are independent; record both.
- Material files are saved under `media/`. The asset canvas is the asset management view, not the directory for generated images; do not move media files to imitate a canvas directory hierarchy.

## Canvas ownership

All canvases live in the **project workspace chosen by the user**, not in the skill installation directory. The default structure is below; an existing project may reuse folders and names the user has confirmed, but still keeps one main script canvas, one main asset canvas, and one production canvas per episode.

```text
project/
└─ canvases/
   ├─ script.json
   ├─ assets.json
   └─ episodes/
      ├─ 001.json
      ├─ 002.json
      └─ …
```

| Canvas | Sole formal content |
| --- | --- |
| Script | Project configuration, source index, chapter events, story skeleton and per-episode outline, adaptation strategy, formal scripts for each episode, canvas path index |
| Assets | Series-wide base and derived assets, parent-child relationships, visual settings, prompts, selected images, episodes used |
| Episode N | Script source/working snapshot for this episode, director plan, storyboard table, reference media nodes, storyboard images, video, selection and delivery records |

The formal text lives in Markdown documents under `docs/`; the script canvas mounts them as `ref` nodes and keeps the index. Entity files under `entities/` hold asset definitions and adopted media; the asset canvas mounts references. Images in an episode canvas are references to the same entity media, not a second formal asset library. There are no cross-canvas edges; read the entity or media path, then mount a reference in this episode. Media files keep their managed paths; do not move generation results under `media/` just to tidy the canvas folder.

## Canvas output

Create or update the following documents under `docs/` and mount their references in the script canvas:

| Document | Content |
| --- | --- |
| Project configuration | Work title, input type/path, source range, total and current episode count, target duration, aspect ratio, narrative/art style and knowledge adopted, applicable commercial constraints |
| Canvas index | Purpose, actual relative path, latest canvas id; add episode canvases after they exist, and do not enter fictitious ids |
| Stage record | Current scope, existing stages/confirmation basis, current stopping point, missing materials, next step |

When a complete final-draft script is already available as an external file or in chat, after the directory is in place **write it verbatim into the per-episode official document**, record the original source and the user's final-draft basis, then read back the complete text. If a corresponding document already exists, verify and reuse it. This branch does not re-create the script, does not require completing the skeleton, and does not re-confirm final content the user has already made clear; episodes outside this production scope do not start downstream work.

Write through `write` or `edit` with the observed revision, then read back the configuration and index, and confirm the paths actually exist and that multiple episodes are not mixed into one canvas. Show the configuration, directory, and next step for user confirmation. After confirmation, projects with a novel input proceed to [Source and chapter events](sourceEvents.md); projects with a complete final-draft script proceed to [Base assets](baseAssets.md) or the specified production stage after the official nodes are written.

Source: v1.1.8 `data/skills/script_agent_decision.md`, `src/routes/project/addProject.ts`. Canvas and folder organization is this skill's migration convention, not the legacy storage structure.
