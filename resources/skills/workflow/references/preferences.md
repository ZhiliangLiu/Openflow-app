# Preferences

This file provides **recommended values and field descriptions**, not preferences already in effect; a specific project's habits are written into the project directory's `AGENTS.md` only after the user confirms them item by item. General rules are in `SKILL.md` and `references/sop/`.

## Confirming preferences at project entry

1. Read the project directory's `AGENTS.md`. If none exists, create the template below and leave suggested values unset. In the same round, read the current canvas overview once and note whether nodes can be written.
2. Confirm one item per turn in this order: image and video models, orientation and main ratio, then [asset and canvas organization](#1-assets-and-canvases). Restate choices already clear and count that as asking. Record each confirmed value immediately and mark undecided values as pending confirmation (`TBD` in the template). Other preferences such as the library, naming, or review stay pending if never asked.
3. When the user says "you decide", apply the suggested value only for the current item and explain the choice and that it can be overridden. Ask the next item as usual.
4. After the three items are confirmed, tell the user that preferences are set and art style is next.

- When this piece generates no imagery at all (only editing real footage, with generation used solely for title cards and packaging), record the model as "this film does not generate", and still place one canvas as default.
- When the user says "don't generate this time", it means no generation in this round, not that this piece has no generation: ask about the model in order as usual; if they do not want to decide, record "pending confirmation" and ask again before writing the first generation prompt.

## Where they live

This file contains **recommended values and field descriptions**. A specific project's preferences are written into the **project directory's `AGENTS.md`** (at the same level as the canvas), not back into this file.

AGENTS.md has four fixed sections: Art style, Model, Aspect ratio, Production preferences.

```markdown
# AGENTS

## Art style
(finalized art-style text in the user's language, one axis per line with the axis name at the start; do not include confirmation images)

## Model
- Image: (TBD)
- Video: (TBD)

## Aspect ratio
- Main format: (TBD)
- Ratio: (TBD)
- Variants: (TBD)

## Production preferences
- Canvas organization: (TBD)
- Asset library: (TBD)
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

**Default: put everything in one canvas.** Assets, the art-style node, and each episode's (or each clip's) shot cards and video nodes all live in the same canvas, separated by area. Propose this first when asking about canvas organization; if the user says "whatever" or "use your judgment", apply it.

| Approach | How to place | When to use |
|---|---|---|
| All in one canvas (default) | Asset area, art-style node, and each episode's area in the same canvas | Most projects; single videos and series too |
| One asset canvas + one canvas per episode | Assets in one canvas, each episode in its own canvas, episode canvases reference assets | Only when the user chooses it, for example with many episodes and a wish to manage them separately |

Asset library: put assets into the library first and keep one copy; the canvas keeps references, not multiple copies.

## 2. Canvas layout

- The art-style note node at the top, the asset area below it; one area per episode, arranged from left to right by episode number, with shot cards on the left and video nodes on the right inside the area. When split across multiple canvases, the episode canvas likewise has shot cards on the left and video nodes on the right.
- Place each shot card beside its video node in sequence. Keep shot cards and the style node available for review. Wire only inputs the generation actually uses, since connected text can be appended to the generation prompt.
- When content grows, separate it by area and zoom out to view; do not split the canvas yourself; split only when the user says so.
- Create one shot card per finalized prompt by saving the generation node XML under `canvases/<canvas>/nodes/` and its layout entry; when the card also needs readable prompt text, add a `note` node with the complete text in `data.text`. The generation recipe under `canvases/<canvas>/nodes/` is the source of truth. Follow [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work) for saving, timing, and verification.

## 3. Naming

- Canvas: one by default, named after the project; the asset area is called `Assets` and episode areas are called `Episode N` (or their equivalent in the project language). When the user chooses splitting, the canvases are called `<project name>-Assets` and `<project name>-Episode N` (using the project language equivalents).
- Nodes: use the character name for characters, the scene name for scenes, and the shot number for shot cards.
- Assets: `character-state-version`; give a new state a new name and do not overwrite old files.
- Versions: v1, v2; do not write final, latest, or fixed.

## 4. Asset library and references

- Assets enter the library after ten tests; those that fail do not.
- Use references in the canvas, do not copy nodes; maintain only one copy of each asset.
- In prompts, use the library's number or name, consistent with the library.
- When a library asset is revised, redo the affected episodes by impact scope, not the whole film.

## 5. Prompts and generation

- The project `AGENTS.md` is the source for the canvas art-style note node. If they differ, synchronize the note to that section. Read [global style](globalStyle.md#10-landing-it-write-into-the-project-directorys-agentsmd) before copying the paragraph into prompts.
- Assets: take them by reference; do not re-describe appearance.
- Generation model: per "Model and prompt rules"; TTS voice and music source: TBD, write them when decided.
- **Generate audio for video: on by default** (generate sound in the same pass when the model supports it). In prompts, still write background noise, timed sound events, and "do not write music"; do not omit the sound block just because it is on by default. Turn it off only temporarily for singing shots, and that is failure handling, not the default: record the track first, then lock lip sync — see `references/methods/sound.md` section 1.

## 6. Review and delivery

- Recommended: sample first, then final cut; when the client asks for a direct final cut, follow the client.
- Reviewer and maximum revision rounds: TBD.
- Which node to write back to, where to export, where to archive: TBD.

## 7. Suggested preferences: short drama and motion comic (effective after confirmation)

The following are only suggestions, not yet in effect; ask about them one by one, and write them into AGENTS.md only after the user agrees:

1. Put everything in one canvas: the art-style node on top, the asset area grouped by character, scene, and prop, and one area per episode.
2. After assets are finished, put them into the asset library first, and keep references in the canvas.
3. Each episode area contains only the episode's shot cards and video nodes.
4. Do not copy asset nodes between episodes; reference them, to avoid two versions of the same character.
5. Only when the user wants to manage assets and episodes separately, switch to "one asset canvas + one canvas per episode".

## 8. Pending confirmation

When unsure, ask first; do not decide for the user without permission:

- Whether the asset library allows the same asset to be referenced by multiple episodes at once
- Whether episode areas are named by episode number or title
- TTS voice and music source
- Maximum review rounds and delivery archive location

## 9. Record format

In AGENTS.md, use short lines, not long tables. When something changes, append the date after the entry:

```markdown
## Model
- Image: OpenFlow latest all-purpose image, lowest resolution
- Video: OpenFlow latest Seedance, lowest resolution

## Aspect ratio
- Main format: vertical / horizontal
- Ratio: 9:16 / 16:9 / 6:7 / 1:1 (the project sets one main ratio)
- Variants: whether separate cutdown ratios are needed

## Production preferences
- Canvas organization: all in one canvas, asset area grouped by character/scene/prop, one area per episode (confirmed 2026-11-26)
- Generated video audio: on by default (confirmed 2026-11-26)
```

## 10. What not to include

- Specific story, dialogue, client names
- One-off decisions (do 30 seconds first this time)
- Unconfirmed guesses
- General rules (those are in SKILL and SOP)
