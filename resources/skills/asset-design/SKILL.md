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
4. Reference sheet generation:
   - Character: horizontal turnaround sheet (head close-up, front full body, right-side 90° full body, back full body) or front portrait close-up.
   - Location: 3/4 wide spatial establishing view with foreground, midground, and background; no characters in frame.
   - Prop: 2x2 sheet (front, right-side 90°, back, material detail close-up).
   - Keep story-specific text, numbers, license plates, and signs identical to the script; exclude watermarks or annotation labels.
5. Confirm compute-consuming image generation batches with the user before triggering generation.
6. Linking reference-sheet generation nodes to entities:
   - Always read `protocol/gen-node` and `protocol/mentions` before authoring `<image-gen>` nodes.
   - Reuse the entity's description in `<prompt>` via `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}` for non-default variants) instead of copying description text verbatim or using bare `@{<entity>}` (bare references consume the primary image and create self-read staleness when saving back).
   - For a non-default variant that should preserve the base identity of `default`, bind the default primary image in `<inputs>` using `<ref role="reference-image" target="<entity>/default#image" />` while keeping `@{<entity>/<variant>#desc}` in `<prompt>`.
   - Never create image generation nodes for `voice` entities; `voice` entities are audio-only.
   - Ordinary node creation, execution, and adoption never write back to `entities/**/*.xml`. Only an explicit user-confirmed save action copies the chosen image into `media/imports/` and inserts `<media>` into the target variant (Save to entity or Save as new variant). To reuse a result elsewhere, save it into the entity variant and reference the entity.

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Character base profile: `character/profile`
- Character non-default variant: `character/variant-state`
- Character reference sheets: `sheet/character-turnaround`, `portrait/front-closeup`, `lighting/studio-neutral`
- Location design and establishing shot: `location/scene-design`, `framing/location-establishing`
- Prop design and reference sheet: `prop/design`, `sheet/prop-2x2`
- Visual style direction: `style/art-direction`
- Voice profile: `voice/profile`
