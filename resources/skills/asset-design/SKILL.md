---
name: asset-design
description: 'Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their canvas reference-sheet generation nodes in Openflow V3.'
metadata:
  version: "3.0.0"
  displayName: Asset design
  author: Openflow
---

# Asset Design

## Scope

Use for creating or updating global Library entities under `entities/**/*.xml` and their reference-sheet generation nodes on a production-unit canvas (`canvases/<canvas>/nodes/<id>.xml`) without running a full multi-episode production pipeline. Characters, locations, props, styles, and voices live in the Library and are visible from every canvas; a generation result is shared by promoting it into an entity variant, never by copying a node between canvases.

## Route the work

For the design craft itself, load the matching skill by name with `read_skill`:

- `reference-analysis`, `reference-binding` — inspect actual/attached reference pictures, assign roles and resolve conflicts; choose addresses, selectors and structured input roles.
- `character-design`, `environment-design`, `prop-design`, `visual-style` — character, location, prop and art-direction design craft.
- `lighting-and-color` — shot light and color; `spatial-composition`, `cinematography`, `character-blocking`, `first-frame-composition` — frame layout, camera, staging and opening-frame work.
- `image-prompting`, `video-prompting` — prompt wording and model syntax; `workflow` — full end-to-end production SOP (`references/methods/assetDesign.md` is the asset method).

Reference and selector grammar is owned by `protocol/mentions`; structured input roles and node XML by `protocol/gen-node`. Do not restate or invent their syntax here.

## Rules

1. Read `protocol/entity` before creating or editing `entities/**/*.xml`; read `protocol/gen-node` and `protocol/mentions` before writing reference-sheet nodes. Run `semantic_query` first to avoid duplicate IDs or aliases, and pass `canvas` when querying nodes in a specific production unit.
2. Entity classification:
   - `character`: recurring roles (exclude one-off background extras appearing in <= 2 shots).
   - `location`: recurring physical spaces.
   - `prop`: story-critical objects whose appearance must stay consistent across shots.
   - `style`: project-wide visual style text and style reference (the Library source for art direction).
   - `voice`: speaker voice profile for audio/TTS nodes.
3. Variants:
   - Store the base appearance in `<variant id="default">`.
   - Create separate `<variant id="...">` entries for costume changes, age shifts, damaged/state changes, or style-line subsets; describe only state deltas while keeping core identity traits fixed.
   - Write a variant as a delta from its most recent prior state, not from the master; carry forward still-valid injuries, dirt and damage. Give new states new names/files and one state per image.
4. Reference sheet generation:
   - Character: horizontal turnaround sheet (head close-up, front full body, right-side 90° full body, back full body) or front portrait close-up.
   - Location: 3/4 wide spatial establishing view with foreground, midground, and background; no characters in frame.
   - Prop: 2x2 sheet (front, right-side 90°, back, material detail close-up).
   - Keep story-specific text, numbers, license plates, and signs identical to the script; exclude watermarks or annotation labels.
   - A character sheet delivers only identity/appearance, a location sheet only space, a prop sheet only the object; sheet backdrop, layout, neutral pose, studio light and annotations never carry into shots. Inspect existing reference images with `view_reference` before reusing or revising them; reuse a visible correctly mapped image before asking for a missing one, and never claim inspection from names or metadata.
5. Confirm compute-consuming image generation batches with the user before triggering generation.
6. Linking reference-sheet generation nodes to entities:
   - Always read `protocol/gen-node` and `protocol/mentions` before authoring `<image-gen>` nodes.
   - Reuse the entity's description in `<prompt>` via `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}` for non-default variants) instead of copying description text verbatim or using bare `@{<entity>}` (bare references also consume and bind the primary image).
   - For a non-default variant that should preserve the base identity of `default`, bind the default primary image in `<inputs>` using `<ref role="reference-image" target="<entity>/default#image" />` while keeping `@{<entity>/<variant>#desc}` in `<prompt>`. Structured targets use unbraced addresses.
   - Never create image generation nodes for `voice` entities; `voice` entities are audio-only.
   - Ordinary node creation, execution, and adoption never write back to `entities/**/*.xml`. Adoption is the user's choice; never auto-adopt a candidate. Only an explicit user-confirmed save action copies the chosen image into `media/imports/` and inserts `<media>` into the target variant (Save to entity or Save as new variant). To reuse a result elsewhere, save it into the entity variant and reference the entity.

## Example

Illustrative `episode01` entity and reference-sheet node:

```xml
<entity id="alice" kind="character" name="Alice">
  <variant id="default" name="Default">
    <desc>Woman in her late 20s, oval face, straight dark brows, small mole under the left eye, black hair in a low bun, lean build. Cream blouse, dark trousers, brown ankle boots.</desc>
    <media id="sheet" src="media/imports/alice-sheet.png" name="Character sheet" />
  </variant>
  <variant id="winter" name="Winter">
    <desc>Changed from default: charcoal wool coat over a cream turtleneck, red scarf, dark trousers, brown ankle boots; hair in a low bun, dry. Same face, hairline, mole and build as default.</desc>
  </variant>
</entity>
```

```xml
<image-gen id="alice-winter-sheet" name="Alice Winter Sheet">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="alice/default#image" />
  </inputs>
  <prompt>@{alice/winter#desc} Horizontal character reference sheet: head close-up, front full body, right-side 90° full body and back full body of the same woman; consistent face, build and winter clothing; hands empty; neutral grey background.</prompt>
</image-gen>
```

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Character base profile: `character/profile`
- Character non-default variant: `character/variant-state`
- Character reference sheets: `sheet/character-turnaround`, `portrait/front-closeup`, `lighting/studio-neutral`
- Location design and establishing shot: `location/scene-design`, `framing/location-establishing`
- Prop design and reference sheet: `prop/design`, `sheet/prop-2x2`
- Visual style direction: `style/art-direction`
- Voice profile: `voice/profile`

## Pitfalls

- Creating entities for one-off extras, decorative props, pure voice characters or non-recurring objects; copying a node between canvases or letting adoption write back into `entities/**/*.xml`.
- Authoring XML or selectors without reading `protocol/entity`, `protocol/gen-node` and `protocol/mentions`; rebuilding variants from the master and losing prior state; putting two states in one sheet.
- Mixing sheet contents (room in character sheet, person in location sheet, hands/scene in prop sheet) or leaking annotations/studio light into shots; using bare `@{entity}` for a description-only prompt instead of `#desc`, duplicating structured refs inline, or generating for `voice` entities.
- Auto-adopting results or generating batches without compute confirmation; requesting missing pictures before reusing visible correctly mapped ones.

## Checks

- [ ] `semantic_query` was run; IDs, aliases and target canvas are unambiguous; required protocols were read.
- [ ] Entity kind, default/variant state deltas and templates match scope; prompts use correct `#desc`/structured inputs without duplication.
- [ ] Sheet layout, exclusions, exact text/numbers and no-annotation rules are stated; sheet artifacts stay out of shots.
- [ ] Compute was approved before generation, adoption remained the user's choice, and entity files were not silently modified.
