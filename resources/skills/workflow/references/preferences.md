# Preferences

This file provides **recommended values and field descriptions**, not preferences already in effect; a specific project's habits are written into the project directory's `AGENTS.md` only after the user confirms them item by item. General rules are in `SKILL.md` and `references/sop/`.

## Project organization and scope

- **One canvas per production unit.** A production unit is one episode, sequence, or standalone video; each gets its own canvas `canvases/<canvas>/` (for example `canvases/ep01/`). Do not put several episodes, asset areas, or style areas in one canvas.
- **Characters, locations, props, styles, voices, and scripts live in the Library.** Entities live in `entities/**/*.xml` and documents in `docs/**/*.md`; both are global and visible from every canvas. Do not create asset copies or style cards on a canvas.
- **Canvas contents:** the production unit's shot generation nodes (`canvases/<canvas>/nodes/<id>.xml`) and free-form `media`, `note`, and `previz` cards only. Canvas has no `ref` or `group` cards; Library entities used by nodes appear in the derived reference rail automatically.
- **Sharing is promotion.** To reuse a generated result in another canvas, save it into an entity variant (Save to entity or Save as new variant), then reference the entity with `@{...}`. Never copy node IDs or node files between canvases.
- **Scripts and shots:** script documents live in `docs/`. Image, video, and audio generation nodes write their prompts from the script and never reference documents or document sections; write the needed dialogue, action, and setting content directly into the prompt. Text generation nodes may reference documents with `@{<doc-id>}` or `@{<doc-id>/<anchor>}`; documents never reference shots.

## Confirming preferences at project entry

1. Read the project directory's `AGENTS.md`. If none exists, create the template below and leave suggested values unset. In the same round, call `getCanvas` once for the current canvas and note its identity and layout state.
2. Confirm one item per turn in this order: image and video models, orientation and main ratio, then production units and Library organization. Restate choices already clear and count that as asking. Record each confirmed value immediately and mark undecided values as pending confirmation (`TBD` in the template). Other preferences such as naming or review stay pending if never asked.
3. When the user says "you decide", apply the suggested value only for the current item and explain the choice and that it can be overridden. Ask the next item as usual.
4. After the items are confirmed, tell the user that preferences are set and art style is next.

- When this piece generates no imagery at all (only editing real footage, with generation used solely for title cards and packaging), record the model as "this film does not generate", and still use one production-unit canvas as the default.
- When the user says "don't generate this time", it means no generation in this round, not that this piece has no generation: ask about the model in order as usual; if they do not want to decide, record "pending confirmation" and ask again before writing the first generation prompt.

## Where they live

This file contains **recommended values and field descriptions**. A specific project's preferences are written into the **project directory's `AGENTS.md`** (at the project root), not back into this file. The art style itself lives in a Library style entity (`entities/<style-id>.xml`); `AGENTS.md` only records its ID and workflow preferences.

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

Keep other content the user originally wrote in AGENTS.md, and change only these sections. **Do not add other sections yourself**: project description, story, category, and one-off decisions (such as "skip generation this time") go into the project directory's working draft or status file, not AGENTS.md.

## Model and prompt rules

Recommended models (ask the user first, write only after confirmation):

| Item | Recommendation |
|---|---|
| Image model | The latest "all-purpose image" model from the OpenFlow provider, at the lowest resolution |
| Video model | The latest Seedance from the OpenFlow provider, at the lowest resolution |

The lowest setting is the starting point: raise it when the final cut needs higher quality; do not raise by default.

## Aspect ratio and format

Aspect ratio is a project engineering preference, not written in the SOP. Decide before starting:

| Item | What to record |
|---|---|
| Orientation | Vertical, horizontal, or both |
| Main ratio | 9:16, 16:9, 6:7, 1:1; a project sets only one main ratio |
| Variants | Whether separate cutdown or placement ratios are needed |
| Resolution tier | Lowest recommended; raise when needed |

Common formats (starting values, not rules): vertical 9:16 and 6:7, horizontal 16:9, square 1:1. The project preference decides which one.

**Prompt format follows the selected model.** For video with Seedance, read `references/methods/formatRules/seedance.md`; with MiniMax H3, read `references/methods/formatRules/minimaxH3.md`; for asset images, read `references/methods/formatRules/assets.md`. Use only one video format per film, and do not run two in parallel. When switching to another model with no corresponding file, follow the closest one and tell the user that this model has no ready-made format rules, then try one clip before generating.

## How to use

- Priority: what the user explicitly says on the spot > this preference file > methodology defaults.
- When the user changes practice: follow the new practice first, then change this entry after finishing, and record the date.
- Do not write project content, story, or one-off decisions here. Record only habits that will be reused.

## 1. Assets and canvases

One canvas per production unit: each episode, sequence, or standalone video has its own canvas. Assets are not placed on a canvas: characters, locations, props, styles, and voices live in the global Library (`entities/**/*.xml`) and are visible from every canvas; scripts, storyboards, lore, and notes live in `docs/**/*.md`. If the user explicitly asks for a different canvas split, follow the user; otherwise use one canvas per production unit.

| Item | Where it lives | How it is used |
|---|---|---|
| Production-unit canvas | `canvases/<canvas>/canvas.json`, `canvases/<canvas>/nodes/<id>.xml` | Holds that unit's shot generation nodes and local notes/previz/media |
| Characters, locations, props, styles, voices | `entities/**/*.xml` (Library) | Global; referenced with `@{...}` in prompts and inputs |
| Scripts, storyboards, lore, notes | `docs/**/*.md` (Library) | Global; text generation nodes may reference document roots or anchored sections |

- **Do not create asset areas or style areas on the canvas.** Global entities used by generation nodes appear automatically in the canvas reference rail; never create `ref` or `group` cards.
- **Promote results instead of sharing nodes.** To reuse a shot result in another production unit, save it into the entity variant that should own it (Save to entity or Save as new variant) and reference the entity. Never copy node IDs between canvases.
- Asset library: keep one copy of each character, scene, prop, and style as a Library entity; adopt chosen results into its variants. The canvas keeps references, not duplicated copies.

## 2. Canvas layout

- Each production-unit canvas arranges its own shot generation nodes from left to right in story order; use `<ref role="sequence" target="..." />` for ordering when shots share a flow. The style entity, character entities, and other Library entities do not occupy cards on the canvas; reference them so they appear in the derived reference rail.
- Place each shot card beside its downstream video node in sequence. Wire only inputs the generation actually uses, since connected text and media are passed into the generation prompt.
- When content grows, separate it by shot order and zoom out to view; do not split a production-unit canvas into asset areas. Create another canvas only for another production unit or when the user asks.
- Create one generation node per finalized prompt by writing `canvases/<canvas>/nodes/<id>.xml`; the node file itself is the card. Use `moveCanvasNodes` when an explicit layout position is needed. When the canvas also needs a readable copy, add a `note` node with the complete text in `data.text`; the node XML is the source of truth. Follow [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work) for saving, timing, and verification.

## 3. Naming

- Canvas: named after the production unit (for example `Episode 1` or `Episode 2`), one canvas per episode or sequence.
- Nodes: use the shot number or descriptive shot name for generation nodes; entity IDs use character, scene, prop, style, or voice names.
- Assets: `character-state-version`; give a new state a new name and do not overwrite old files.
- Versions: v1, v2; do not write final, latest, or fixed.

## 4. Asset library and references

- Library entities are the single source for characters, locations, props, styles, and voices; each has one base variant plus state variants.
- Use entity references in prompts and `<inputs>` (`@{...}`); text generation nodes may reference documents with `@{...}`, but image, video, and audio generation prompts never reference documents or document sections. Do not copy nodes or duplicate entity files onto a canvas.
- Promote a chosen result into the owning entity variant rather than copying a node to another canvas; then reference the entity from any canvas.
- When a Library entity is revised, redo only the affected shots or episodes by impact scope, not the whole film.

## 5. Prompts and generation

- The style entity in the Library (`kind="style"`) is the source of the art style text and any style reference image. Reference it with `@{<style-id>}` (or a variant for a selected axis subset); never copy its text into AGENTS.md or a canvas note. Read [global style](globalStyle.md#10-landing-it-save-the-style-in-the-library) before writing or updating the style.
- Assets: take them by reference; do not re-describe appearance.
- Generation model: per "Model and prompt rules"; TTS voice and music source: TBD, write them when decided.
- **Generate audio for video: on by default** (generate sound in the same pass when the model supports it). In prompts, still write background noise, timed sound events, and "do not write music"; do not omit the sound block just because it is on by default. Turn it off only temporarily for singing shots, and that is failure handling, not the default: record the track first, then lock lip sync — see `references/methods/sound.md` section 1.

## 6. Review and delivery

- Recommended: sample first, then final cut; when the client asks for a direct final cut, follow the client.
- Reviewer and maximum revision rounds: TBD.
- Which node to write back to, where to export, where to archive: TBD.

## 7. Suggested preferences: short drama and motion comic (effective after confirmation)

The following are only suggestions, not yet in effect; ask about them one by one, and write them into AGENTS.md only after the user agrees:

1. Use one canvas per episode (the episode is the production unit); a standalone short video uses one canvas.
2. Keep characters, locations, props, styles, and voices as Library entities under `entities/`; keep scripts and storyboards in `docs/`.
3. Each episode canvas contains only that episode's shot generation nodes and local notes/previz; no asset areas or style cards.
4. Share across episodes by promoting adopted results into entity variants and referencing the entities; never copy node IDs between episode canvases.
5. Use canvas notes only for local director remarks; styles, scripts, and assets live in the Library, visible from every canvas.

## 8. Pending confirmation

When unsure, ask first; do not decide for the user without permission:

- Whether a single production unit should be split into more than one canvas (follow the user's explicit instruction)
- Whether episode canvases are named by episode number or title
- TTS voice and music source
- Maximum revision rounds and delivery archive location

## 9. Record format

In AGENTS.md, use short lines, not long tables. When something changes, append the date after the entry:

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

## 10. What not to include

- Specific story, dialogue, client names
- One-off decisions (do 30 seconds first this time)
- Unconfirmed guesses
- General rules (those are in SKILL and SOP)
