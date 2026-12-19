# Preferences

This file lists recommended values and field descriptions, not preferences in effect. A project records confirmed habits in its root `AGENTS.md`; the art style itself lives in a Library style entity (`entities/<style-id>.xml`), and `AGENTS.md` records its ID and workflow preferences. General rules are in `SKILL.md` and `references/sop/`. Priority: the user's explicit instruction on the spot > the project's recorded preferences > methodology defaults. When the user changes practice, follow it first, then update the `AGENTS.md` entry after finishing and record the date.

## Project organization and scope

- **One canvas per production unit** (episode, sequence, or standalone video) at `canvases/<canvas>/` (for example `canvases/ep01/`). Do not put several episodes, asset areas, or style areas on one canvas; follow the user only if they explicitly ask for a different split.
- **Assets live in the Library.** Characters, locations, props, styles, and voices live in `entities/**/*.xml`; scripts, storyboards, lore, and notes live in `docs/**/*.md`. Both are global and visible from every canvas. Reference them with `@{...}` in prompts and inputs; never place asset copies or style cards on a canvas.
- **Canvas contents:** the production unit's shot generation nodes (`canvases/<canvas>/nodes/<id>.xml`) and free-form `media`, `note`, and `previz` cards only. There are no `ref` or `group` cards; Library entities used by generation nodes appear in the derived reference rail automatically.
- **Sharing is promotion.** To reuse a generated result in another canvas, save it into an entity variant (Save to entity or Save as new variant) and reference the entity; never copy node IDs or node files between canvases.
- **Scripts and shots:** script documents live in `docs/`. Image, video, and audio generation prompts never reference documents or sections; write the needed dialogue, action, and setting content directly into the prompt. Text generation nodes may reference documents with `@{<doc-id>}` or `@{<doc-id>/<anchor>}`; documents never reference shots.

## Confirming preferences at project entry

1. Read the project directory's `AGENTS.md`. If none exists, create the template below with suggested values unset. In the same round, call `getCanvas` once for the current canvas and note its identity and layout state.
2. Confirm one item per turn in this order: image and video models, orientation and main ratio, then production units and Library organization. Restate choices already clear and count that as asking. Record each confirmed value immediately and mark undecided values as pending confirmation (`TBD` in the template); other preferences such as naming or review stay pending if never asked.
3. When the user says "you decide", apply the suggested value only for the current item and explain the choice and that it can be overridden. Ask the next item as usual.
4. After the items are confirmed, tell the user that preferences are set and art style is next.

- When this piece generates no imagery at all (only editing real footage, with generation used solely for title cards and packaging), record the model as "this film does not generate", and still use one production-unit canvas as the default.
- When the user says "don't generate this time", it means no generation in this round, not that this piece has no generation: ask about the model in order as usual; if they do not want to decide, record "pending confirmation" and ask again before writing the first generation prompt.

## Where they live

Write a specific project's preferences into the project root `AGENTS.md`, not this file. Keep other content the user originally wrote and change only these sections. Do not add other sections yourself: project description, story, category, and one-off decisions (such as "skip generation this time") go into the project directory's working draft or status file. Never record specific story, dialogue, client names, unconfirmed guesses, or general rules in `AGENTS.md`.

```markdown
# AGENTS

## Style
- Style entity: (TBD; global Library entity under entities/)

## Model
- Image: (TBD)
- Video: (TBD)

## Aspect ratio
- Main format: (TBD)
- Ratio: (TBD)
- Variants: (TBD)

## Production preferences
- Canvas organization: one canvas per production unit (episode or sequence)
- Asset library: Library entities under entities/, shared by reference; promote results into variants instead of copying nodes
- Naming: (TBD)
- Review: (TBD)
- Video audio: generated audio on by default (generated in the same pass when the model supports it)
```

## Model and prompt rules

Recommended models (ask the user first, write only after confirmation): image model = the latest "all-purpose image" model from the OpenFlow provider at the lowest resolution; video model = the latest Seedance from the OpenFlow provider at the lowest resolution. The lowest setting is the starting point: raise it when the final cut needs higher quality; do not raise by default.

Prompt format follows the selected model. For video with Seedance read `references/methods/formatRules/seedance.md`; with MiniMax H3 read `references/methods/formatRules/minimaxH3.md`; for asset images read `references/methods/formatRules/assets.md`. Use only one video format per film and do not run two in parallel. When switching to another model with no corresponding file, follow the closest one, tell the user this model has no ready-made format rules, then try one clip before generating.

## Aspect ratio and format

Aspect ratio is a project engineering preference, not written in the SOP; decide before starting: orientation (vertical, horizontal, or both); main ratio (9:16, 16:9, 6:7, 1:1; one main ratio per project); variants (whether separate cutdown or placement ratios are needed); resolution tier (lowest recommended; raise when needed). Common formats as starting values, not rules: vertical 9:16 and 6:7, horizontal 16:9, square 1:1; the project preference decides.

## Canvas layout

Each production-unit canvas arranges its shot generation nodes from left to right in story order; use `<ref role="sequence" target="..." />` for ordering when shots share a flow. Library entities do not occupy cards on the canvas; reference them so they appear in the derived reference rail. Place each shot card beside its downstream video node in sequence, and wire only inputs the generation actually uses since connected text and media are passed into the prompt. When content grows, separate it by shot order and zoom out; do not split a production-unit canvas into asset areas—create another canvas only for another production unit or when the user asks. Create one generation node per finalized prompt by writing `canvases/<canvas>/nodes/<id>.xml`; the node file itself is the card. Use `moveCanvasNodes` for an explicit layout position. When the canvas also needs a readable copy, add a `note` node with the complete text in `data.text`; the node XML is the source of truth. Follow [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work) for saving, timing, and verification.

## Naming

Canvas: named after the production unit (for example `Episode 1` or `Episode 2`). Nodes: shot number or descriptive shot name for generation nodes; entity IDs use character, scene, prop, style, or voice names. Assets: `character-state-version`; give a new state a new name and do not overwrite old files. Versions: v1, v2; do not write final, latest, or fixed.

## Asset library and references

Library entities are the single source for characters, locations, props, styles, and voices; keep one copy of each and adopt chosen results into its base variant or state variants—the canvas keeps references, not duplicated copies. Use entity references in prompts and `<inputs>` (`@{...}`); text nodes may reference documents with `@{...}`, but image, video, and audio generation prompts never reference documents or sections. Do not copy nodes or duplicate entity files onto a canvas. Promote a chosen result into the owning entity variant rather than copying a node to another canvas; then reference the entity from any canvas. When a Library entity is revised, redo only the affected shots or episodes by impact scope, not the whole film.

## Prompts and generation

- The style entity in the Library (`kind="style"`) is the source of art style text and any style reference image. Reference it with `@{<style-id>}` (or a variant for a selected axis subset); never copy its text into `AGENTS.md` or a canvas note. Read [global style](globalStyle.md#10-landing-it-save-the-style-in-the-library) before writing or updating the style.
- Assets: take them by reference; do not re-describe appearance. Generation model: per "Model and prompt rules"; TTS voice and music source: TBD, write when decided.
- **Generate audio for video: on by default** (generate sound in the same pass when the model supports it). In prompts, still write background noise, timed sound events, and "do not write music"; do not omit the sound block just because it is on by default. Turn it off only temporarily for singing shots, as failure handling, not the default: record the track first, then lock lip sync—see `references/methods/sound.md` section 1.

## Review and delivery

Recommended: sample first, then final cut; when the client asks for a direct final cut, follow the client. Reviewer and maximum revision rounds: TBD. Which node to write back to, where to export, where to archive: TBD.

## Suggested preferences: short drama and motion comic (effective after confirmation)

The general organization defaults above are also the short-drama and motion-comic suggestions: confirm them one by one with the user and write them into `AGENTS.md` only after the user agrees. In particular: one canvas per episode (a standalone short video uses one canvas); characters, locations, props, styles, and voices stay in Library entities and scripts/storyboards in `docs/`; each episode canvas contains only that episode's shot generation nodes and local notes/previz, with no asset areas or style cards; share across episodes by promoting adopted results into entity variants and referencing the entities, never by copying node IDs; use canvas notes only for local director remarks, since styles, scripts, and assets live in the Library and are visible from every canvas.

## Pending confirmation

When unsure, ask first; do not decide for the user without permission: whether a single production unit should be split into more than one canvas (follow the user's explicit instruction); whether episode canvases are named by episode number or title; TTS voice and music source; maximum revision rounds and delivery archive location.

## Record format

In `AGENTS.md`, use short lines, not long tables. When something changes, append the date after the entry:

```markdown
## Style
- Style entity: ink-style (confirmed 2026-11-26)

## Model
- Image: OpenFlow latest all-purpose image, lowest resolution
- Video: OpenFlow latest Seedance, lowest resolution

## Aspect ratio
- Main format: vertical / horizontal
- Ratio: 9:16 / 16:9 / 6:7 / 1:1 (the project sets one main ratio)
- Variants: whether separate cutdown ratios are needed

## Production preferences
- Canvas organization: one canvas per production unit, Library entities shared by reference (confirmed 2026-11-26)
- Generated video audio: on by default (confirmed 2026-11-26)
```
