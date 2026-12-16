---
name: asset-design
description: 'Extract, define, and maintain reusable project entities (character, location, prop, style, voice) and their variants in Openflow V3.'
metadata:
  version: "2.0.0"
  displayName: Asset design
  author: Openflow
---

# Asset Design

## Scope

Use for creating or updating project entities under `entities/*.xml` and reference sheet generation nodes under `canvases/<canvas>/nodes/*.xml` without running a full multi-episode production pipeline.

## Rules

1. Read `protocol/entity` before creating or editing `entities/*.xml`; run `semantic_query` first to avoid duplicate IDs or aliases.
2. Entity classification:
   - `character`: recurring roles (exclude one-off background extras appearing in <= 2 shots).
   - `location`: recurring physical spaces.
   - `prop`: story-critical objects whose appearance must stay consistent across shots.
   - `style`: project-wide visual style that propagates staleness when changed.
   - `voice`: speaker voice profile for audio/TTS nodes.
3. Variants:
   - Store the base appearance in `<variant id="default">`.
   - Create separate `<variant id="...">` entries for costume changes, age shifts, or damaged/state changes; describe only state deltas while keeping core identity traits fixed.
4. Reference sheet generation:
   - Character: horizontal turnaround sheet (head close-up, front full body, right-side 90° full body, back full body) or front portrait close-up.
   - Location: 3/4 wide spatial establishing view with foreground, midground, and background; no characters in frame.
   - Prop: 2x2 sheet (front, right-side 90°, back, material detail close-up).
   - Keep story-specific text, numbers, license plates, and signs identical to the script; exclude watermarks or annotation labels.
5. Confirm compute-consuming image generation batches with the user before triggering generation.
6. Linking entity-reference generation nodes (`canvases/<canvas>/nodes/*.xml`) to entities (`entities/*.xml`):
   - Always read `protocol/gen-node` and `protocol/mentions` before authoring entity-reference `<image-gen>` nodes.
   - Reuse the entity's description in `<prompt>` via `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}` for non-default variants) instead of copying description text verbatim or using bare `@{<entity>}` (bare references consume the primary image and create self-read staleness when saving back).
   - For a non-default variant that should preserve the base identity of `default`, bind the default primary image in `<inputs>` using `<ref role="reference-image" target="<entity>/default#image" />` while keeping `@{<entity>/<variant>#desc}` in `<prompt>`.
   - Never create image generation nodes for `voice` entities; `voice` entities are audio-only.
   - Ordinary node creation, execution, and adoption never write back to `entities/*.xml`. Only an explicit user-confirmed save action copies the chosen image into `media/imports/` and inserts `<media>` into the target variant.

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Character base profile: `character/profile`
- Character non-default variant: `character/variant-state`
- Character reference sheets: `sheet/character-turnaround`, `portrait/front-closeup`, `lighting/studio-neutral`
- Location design and establishing shot: `location/scene-design`, `framing/location-establishing`
- Prop design and reference sheet: `prop/design`, `sheet/prop-2x2`
- Visual style direction: `style/art-direction`
- Voice profile: `voice/profile`
