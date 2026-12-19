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

Use when creating or updating global Library entities under `entities/**/*.xml` and their reference-sheet generation nodes under `canvases/<canvas>/nodes/<id>.xml`, without running a full production pipeline. Library entities are visible from every canvas; to reuse a generation result elsewhere, promote it into an entity variant, never copy a node between canvases.

## Route the work

Read `protocol/entity` before editing `entities/**/*.xml`, and `protocol/gen-node` and `protocol/mentions` before writing nodes. Run `semantic_query` first to avoid duplicate IDs or aliases, passing `canvas` when checking nodes in a production unit. Load the matching craft skill for the work (`character-design`, `environment-design`, `prop-design`, `visual-style`), `reference-analysis`/`reference-binding` for inspecting references and choosing roles, and `image-prompting` for prompt wording. Full production is owned by `workflow` (`references/methods/assetDesign.md`).

## Rules

- **Entity kinds:** `character` for recurring roles (not one-off background extras appearing in two or fewer shots), `location` for recurring spaces, `prop` for story-critical objects, `style` for project-wide art direction, `voice` for audio/TTS speaker profiles.
- **Variants:** keep base appearance in `<variant id="default">`; create named variants for costume, age, damage or style subsets. Write each state as a delta from its most recent prior state, carrying forward still-valid changes; one state per image, each with a new name. Keep core identity traits fixed across variants.
- **Sheets:** character turnaround (head close-up plus front, right-side 90° and back full-body views) or front portrait; location 3/4 wide empty establishing view; prop 2×2 sheet (front, right side 90°, back, material detail). Keep story text, numbers, signs and license plates exact; exclude watermarks and annotation labels. A sheet owns only identity, space or object — its backdrop, panel layout, neutral pose and studio light never carry into shots.
- **Reference-sheet nodes:** in `<prompt>` reference the entity with `@{<entity>#desc}` or `@{<entity>/<variant>#desc}` instead of copying description text or using bare `@{<entity>}` (bare also binds the primary image). For a non-default variant that must preserve `default`, bind `<ref role="reference-image" target="<entity>/default#image" />` with an unbraced target. Never create image-generation nodes for `voice` entities.
- **Inspection and media:** inspect existing reference images with `view_reference` before reusing or revising them; reuse a visible correctly mapped image before asking for a missing one, and never claim inspection from names or metadata or describe an unviewed target state as fact.

## Default Templates

If the user supplied `@template:` blocks, follow them. Otherwise load applicable templates with `read_template`: `character/profile`, `character/variant-state`, `sheet/character-turnaround`, `portrait/front-closeup`, `lighting/studio-neutral`, `location/scene-design`, `framing/location-establishing`, `prop/design`, `sheet/prop-2x2`, `style/art-direction`, `voice/profile`.

## Compute and adoption

Confirm compute-consuming image batches with the user before generating. Node creation, execution and adoption never write `entities/**/*.xml`; adoption remains the user's choice. Only an explicit user-confirmed save action copies the chosen image into `media/imports/` and updates the target variant.

## Example

```xml
<image-gen id="alice-winter-sheet" name="Alice Winter Sheet">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="alice/default#image" />
  </inputs>
  <prompt>@{alice/winter#desc} Horizontal character reference sheet: head close-up, front full body, right-side 90° full body and back full body of the same woman; consistent face, build and winter clothing; hands empty; neutral grey background.</prompt>
</image-gen>
```
