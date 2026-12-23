# Preferences

This file lists recommended values and field descriptions, not preferences in effect. A project records creative defaults and model defaults in `openflow.toml` (schema in skill `protocol/manifest`) and workflow preferences in its root `AGENTS.md`; the art style itself lives in a Library style entity (`entities/<style-id>.xml`), and `AGENTS.md` records its entity ID and workflow preferences. General rules are in `references/sopRouting.md` and the selected SOP under `references/sop/`. Priority: the user's explicit instruction on the spot > the project's recorded preferences > methodology defaults. When the user changes practice, follow it first, then update the recorded entry after finishing and record the date as `YYYY-MM-DD`.

## Project organization and scope

- **One canvas per production unit** (episode, sequence, or standalone video) at `canvases/<canvas>/` (for example `canvases/ep01/`). Do not put several episodes, asset areas, or style areas on one canvas; follow the user only if they explicitly ask for a different split.
- **Assets live in the Library.** Characters, locations, props, styles, and voices live in `entities/**/*.xml`; scripts, storyboards, lore, and notes live in `docs/**/*.md`. Both are global and visible from every canvas. Reference them with `@{...}` in prompts and inputs; never place asset copies or style cards on a canvas.
- **Canvas contents:** the production unit's shot generation nodes (`canvases/<canvas>/nodes/<id>.xml`) and free-form `media` and `note` cards only. There are no `ref` or `group` cards; Library entities used by generation nodes appear in the derived reference rail automatically.
- **Sharing is promotion.** To reuse a generated result in another canvas, save it into an entity variant (Save to entity or Save as new variant) and reference the entity; never copy node IDs or node files between canvases.
- **Scripts and shots:** script documents live in `docs/`. Image, video, and audio generation prompts never reference documents or sections; write the needed dialogue, action, and setting content directly into the prompt. Text generation nodes may reference documents with `@{<doc-id>}` or `@{<doc-id>/<anchor>}`; documents never reference shots.

## Confirming preferences at project entry

1. Read `openflow.toml` per skill `protocol/manifest` and the project root `AGENTS.md`. If `AGENTS.md` does not exist, create the template below with suggested values unset. Inspect the user's configured providers and available models before proposing a default; never assume a provider or model name. In the same round, call `getCanvas` once for the current canvas and note its identity and layout state.
2. Confirm one item per turn in this order: image and video model defaults, orientation and main ratio with resolution, fps, and language, then production units and Library organization. Write confirmed model defaults to `[model_defaults]` and creative defaults (`aspect_ratio`, `resolution`, `fps`, `language`) to `[creative_defaults]` in `openflow.toml`; write workflow preferences to `AGENTS.md`. Restate choices already clear and count that as asking. Record each confirmed value immediately and mark undecided values as pending confirmation (`TBD` in the templates); other preferences such as naming or review stay pending if never asked.
3. When the user says "you decide", apply the suggested value only for the current item and explain the choice and that it can be overridden. Ask the next item as usual.
4. After the items are confirmed, tell the user that preferences are set and art style is next (for a novel, the initial reading and framing card come first).

- When this piece generates no imagery at all (only editing real footage, with generation used solely for title cards and packaging), record "this film does not generate" in the production notes document under `docs/` and still use one production-unit canvas as the default.
- When the user says "don't generate this time", it means no generation in this round, not that this piece has no generation: ask about the model in order as usual; if they do not want to decide, leave the value pending confirmation and ask again before writing the first generation prompt.

## Where they live

Write a specific project's creative defaults and model defaults into `openflow.toml`, and workflow preferences into the project root `AGENTS.md`, not this file. Keep other content the user originally wrote and change only these sections. Do not add other sections yourself: project description, story, category, and one-off decisions (such as "skip generation this time") go into the production notes document under `docs/`. Never record specific story, dialogue, client names, unconfirmed guesses, model or provider values, aspect ratio, resolution, fps, or language in `AGENTS.md`.

```markdown
# AGENTS

## Style
- Style entity: (TBD; global Library entity under entities/)

## Production preferences
- Canvas organization: one canvas per production unit (episode or sequence)
- Asset library: Library entities under entities/, shared by reference; promote results into variants instead of copying nodes
- Naming: (TBD)
- Review: (TBD)
- Video audio: generated audio on by default (generated in the same pass when the model supports it)
```

## Model and prompt rules

Model defaults live in `openflow.toml` `[model_defaults]` as paired `<task>_provider` and `<task>_model` entries for `text`, `image`, `video`, and `audio`; a generation node inherits them unless it writes both provider and model. Ask the user first and write only after confirmation. Start at the lowest resolution tier that meets the deliverable and raise it when the final cut needs higher quality. Inspect the user's configured providers, available models, and active model schema rather than assuming a provider or model name; capabilities, prompt syntax, and limits come from that schema and the model's format file.

Prompt format follows the selected model. For video with Seedance read `references/methods/formatRules/seedance.md`; with MiniMax H3 read `references/methods/formatRules/minimaxH3.md`; with Gemini Omni read `references/methods/formatRules/geminiOmni.md`; for asset images read `references/methods/formatRules/assets.md`. When a film mixes video models, each node follows its own model's format and the constants (anchor phrases, place, light, lens) stay the same in all of them. When the configured video model has no format file of its own, read `references/methods/formatRules/generic.md`, tell the user that this model has no ready-made format rules, then try one clip before generating a batch.

## Aspect ratio and format

`[creative_defaults]` in `openflow.toml` holds the machine-read `aspect_ratio`, `resolution`, `fps`, and `language` (required fields per skill `protocol/manifest`); record confirmed values there and preserve the app-owned fields. Confirm orientation (vertical, horizontal, or both), one main ratio (9:16, 16:9, 6:7, 1:1; one main ratio per project), resolution tier, fps, and project language; write the main ratio as `aspect_ratio`. Record variant cutdown ratios and per-deliverable orientation notes in the production notes, because `openflow.toml` carries one main `aspect_ratio`. Common formats as starting values, not rules: vertical 9:16 and 6:7, horizontal 16:9, square 1:1; the project preference decides.

## Canvas layout

Each production-unit canvas arranges its shot generation nodes from left to right in story order; use the `sequence` input role for ordering when shots share a flow (skill `protocol/gen-node`). Library entities do not occupy cards on the canvas; reference them so they appear in the derived reference rail. Place each shot card beside its downstream video node in sequence, and bind only the structured input slots the generation actually uses. When content grows, separate it by shot order and zoom out; do not split a production-unit canvas into asset areas—create another canvas only for another production unit or when the user asks. Create one generation node per finalized prompt by writing `canvases/<canvas>/nodes/<id>.xml`; the node file itself is the card. Use `moveCanvasNodes` for an explicit layout position. When the canvas also needs a readable copy, add a `note` node with the complete text in `data.text`; the node XML is the source of truth. Follow `references/methods/canvasAndDelivery.md` section 6 for saving, timing, and verification.

## Naming

Canvas: named after the production unit (for example `Episode 1` or `Episode 2`). Nodes: shot number or descriptive shot name for generation nodes; entity IDs use character, scene, prop, style, or voice names. Entity state changes use a new `<variant id="...">` inside the owning entity XML under `entities/**/*.xml`, with its own `<desc>` and media; write each state as a delta from its most recent prior state and give it a stable variant ID under the project naming convention, leaving old variants and files intact (see skill `protocol/entity` and skill `asset-design`). Versions: v1, v2; do not write final, latest, or fixed.

## Asset library and references

Library entities are the single source for characters, locations, props, styles, and voices; keep one copy of each and adopt chosen results into its base variant or state variants—the canvas keeps references, not duplicated copies. Use semantic entity references in prompts and structured inputs (skill `protocol/mentions`); text nodes may reference documents, but image, video, and audio generation prompts never reference documents or sections. Do not copy nodes or duplicate entity files onto a canvas. Promote a chosen result into the owning entity variant rather than copying a node to another canvas; then reference the entity from any canvas. When a Library entity is revised, redo only the affected shots or episodes by impact scope, not the whole film.

## Prompts and generation

- The style entity in the Library (`kind="style"`) is the source of art style text and any style reference image. Reference it with `@{<style-id>}` (or a variant for a selected axis subset); never copy its text into `AGENTS.md` or a canvas note. Read `references/globalStyle.md` before writing or updating the style.
- Assets: take them by reference; do not re-describe appearance. Generation model: per "Model and prompt rules"; TTS voice and music source: TBD, write when decided.
- **Generate audio for video: on by default** (generate sound in the same pass when the model supports it). In prompts, still write room tone, sound events, and positive diegetic-sound wording (`Only on-location ambience and diegetic sound: ...`); do not omit the sound block just because audio is on by default. The routes for a fixed voice, narration, and external lip sync are in `references/methods/sound.md` section 1. MiniMax H3's `non_diegetic_music: N/A` syntax belongs to `references/methods/formatRules/minimaxH3.md`.

## Review and delivery

Recommended: sample first, then final cut; when the client asks for a direct final cut, follow the client. Reviewer and maximum revision rounds: TBD. Export and archive locations: TBD.

## Suggested preferences: short drama and motion comic (effective after confirmation)

The general organization defaults above are also the short-drama and motion-comic suggestions: confirm them one by one with the user and write them into `AGENTS.md` only after the user agrees. In particular: one canvas per episode (a standalone short video uses one canvas); characters, locations, props, styles, and voices stay in Library entities and scripts/storyboards in `docs/`; each episode canvas contains only that episode's shot generation nodes and local notes, with no asset areas or style cards; share across episodes by promoting adopted results into entity variants and referencing the entities, never by copying node IDs; use canvas notes only for local director remarks, since styles, scripts, and assets live in the Library and are visible from every canvas.

## Pending confirmation

When unsure, ask first; do not decide for the user without permission: whether a single production unit should be split into more than one canvas (follow the user's explicit instruction); whether episode canvases are named by episode number or title; TTS voice and music source; maximum revision rounds and delivery archive location.

## Record format

Record confirmed `[creative_defaults]` and `[model_defaults]` in `openflow.toml` per skill `protocol/manifest`. In `AGENTS.md`, use short lines, not long tables. When something changes, append the date after the entry as `YYYY-MM-DD`:

```markdown
## Style
- Style entity: ink-style (confirmed YYYY-MM-DD)

## Production preferences
- Canvas organization: one canvas per production unit, Library entities shared by reference (confirmed YYYY-MM-DD)
- Naming: (TBD)
- Review: (TBD)
- Generated video audio: on by default (confirmed YYYY-MM-DD)
```
