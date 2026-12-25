---
name: asset-design
description: 'Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their reference-sheet nodes, including recognizable character/location/prop/style design rules. Use for "create a character sheet", "design this character/location/prop", "add a costume or injury variant", "lock the project visual style", or "extract assets from the script".'
metadata:
  version: "3.0.0"
  displayName: Asset design
  author: Openflow
---

# Asset Design

## Scope

Use when creating or updating global Library entities under `entities/**/*.xml` and their reference-sheet generation nodes under `canvases/<canvas>/nodes/<id>.xml`, without running a full production pipeline. Library entities are visible from every canvas; to reuse a generation result elsewhere, promote it into an entity variant, never copy a node between canvases.

## Route the work

Read `protocol/entity` before editing `entities/**/*.xml`, and `protocol/gen-node` and `protocol/mentions` before writing nodes. Run `semantic_query` first to avoid duplicate IDs or aliases, passing `canvas` when checking nodes in a production unit.

Load `image-prompting` for prompt wording, `visual-review` for inspecting references, and `shot-craft` for camera or shot light decisions; full production is owned by `workflow` (`references/methods/assetDesign.md`).

## Rules

- **Order of work:** tier assets by appearance frequency × narrative weight. Location masters rank with character sheets, because a space drifts faster than a face. In a pilot, build only the assets its episodes use (episodes 1–3 of a 3-episode pilot). Before the full batch, test the protagonist, opponent, main location master and core prop in motion. Tiers and tests: `workflow` reference `references/methods/assetDesign.md` sections 1 and 6.
- **Entity kinds:** `character` for recurring roles; single-episode characters with a face and role do not become Library entities—`>= 2` segments gets one reference image named with the episode number, otherwise describe in words. `location` for recurring spaces; `prop` for story-critical objects; `style` for project-wide art direction; `voice` for TTS/speaker profiles.
- **Variants:** keep base appearance in `<variant id="default">`; create named variants for costume, age or damage. Work out each state from its most recent prior state and carry forward still-valid changes, but write its `<desc>` as the full visible state, because it expands alone without `default`; one state per image, each with a new name. Number states in story order and use that number in the variant ID and the asset table (`state02-torn-sleeve`; state 01 is `default`), so storyboard rows bind the exact variant. Keep core identity traits fixed across variants.
- **Sheet layouts:** character turnaround (head close-up plus front, right-side 90° and back full-body views) or front portrait; location 3/4 wide empty establishing view; prop 2×2 sheet (front, right side 90°, back, material detail). See `workflow` reference `references/methods/formatRules/assets.md` for sheet formats.
- **Single views beside the turnaround:** the four-view sheet stays the design master. Also keep a front face close-up and a front full-body view as separate images, because a video model reads one person in one picture more reliably than a panel. Crop them from the approved sheet, so the identity keeps a single source; generate a view only when the crop is too small, with the sheet as its reference. Bind the view that fits the shot size, not both.
- **Sheet exclusions and ownership:** keep story text, numbers, signs and license plates exact; keep watermarks, annotation labels and hands/holders out by writing what fills the frame, otherwise shots inherit flat studio light, grids, or neutral backdrops. A sheet owns only identity, space or object — its backdrop, panel layout, neutral pose and studio light never carry into shots.
- **Reference-sheet nodes:** follow `protocol/gen-node` and `protocol/mentions`; in `<prompt>` reference the entity with the description selector instead of copying description text or using a bare reference (bare references also bind the primary image).
- For a non-default variant that must preserve `default`, bind the `default` primary image as a `reference-image` input with an unbraced target. Never create image-generation nodes for `voice` entities.
- **Inspection and media:** inspect existing reference images before reusing or revising them as `visual-review` describes, reusing a visible correctly mapped image before asking for a missing one; a filename or description never proves what an image shows, so never claim inspection from names or metadata or describe an unviewed target state as fact.

## Design rules

### Characters

- **Identity anchors:** write observable, reusable design facts, not a biography. Keep identity recognizable across expressions, actions, angles and shot sizes through face structure, age presentation, skin/fur, hair base, build, proportions, silhouette and stable marks.
- **State and variants:** state changes with story time (outfit, hair styling, wetness, dirt, wounds, carried items, active effects) and follows a plot event, not a rendering change. Record original state, trigger, new state and duration; change a variant from the previous state, not the master, and keep momentary expression or pose in shots.
- **Face vocabulary:** replace vague praise with visible structure and choose a few recognition anchors that read at normal shot size; do not stack jewelry, scars and accessories. Keep stable asymmetry fixed and never mirror it in reverse shots. The reference image is the primary face source; a shot prompt needs only this frame's few anchors and state the image does not show.
- **Recognition and public looks:** for look-alikes, give distinct visible who-is-who differences (silhouette, mass, clothing, standing position) so assets and prompts cannot swap them. A public identity's normal sheet draws the public look with at most one subtle hint; a revealed look is a separate variant, and glow, aura and trigger effects stay out of normal sheets.
- **Face safety:** the face is a no-touch zone in retouching: do not reshape, beautify, smooth skin, slim the face, change age or relight.

### Locations

- **Name, alias, description:** give the entity a neutral spatial `name` ("East wing bedroom") and keep the owner's version ("Lin Xiao's bedroom") as an `<alias>`, so scripts still find it. Write `<desc>` as what a camera sees after everyone has left: layout, structures, materials, wear and fixed light source positions. Character names, ownership and story actions draw people into the empty set, and a time-of-day cast fights every shot set at another hour; put day, night or weather in a variant or the shot. From a novel, use the two passes in `workflow` reference `references/methods/novelAdaptation.md` section 3.
- **One master, then sub-areas:** fix one complete traversable spatial master first — boundaries, orientation, entries/exits, fixed structures, terrain and height changes — before framing. One asset image contains one location; if too wide for one readable image, declare a sub-area.
- Sub-areas take only a bounded part of the master and inherit its structure, orientation and fixed furnishings, stating only local additions, occlusions and access; a new camera position or shot size never creates a new master.
- **Landmarks and relations:** choose stable, distinguishable named anchors (distinct names for multiple doors and windows) and write relations from anchors, not free-floating left/right. Include at least one grabbable blocking anchor with place and height.
- Keep landmarks consistent across shots and sub-areas; do not move furniture or doors for camera convenience. Record dimension anchors as known facts, proposed design targets, or body-scale relations, never as measurements guessed from an uncalibrated still.
- **Place, sources and light:** specify materials, wear/use marks, color range and era/region cues; record where windows, doors, lamps, fireplaces and practical sources sit (and whether switchable), plus one coherent source direction for the master view.
- A location reference owns architecture, materials, geography, landmarks and source positions — not shot camera angle, framing, cropping, action or final grade; shot light belongs to `shot-craft`. Keep inherent base colors separate from time-of-day casts: a night state changes lighting facts, not the wall's base color.
- **Location sheet:** one wide 3/4 view with foreground/midground/background layers, clear architectural read, one light logic and real surface wear, showing only the empty, still set with its fixed furnishings. If a usable location image exists, preserve its layout and materials rather than re-imagining the room.

### Props

- **Name and description:** open `<desc>` with the object category ("Brass pocket watch, ..."), because the category is what the model draws first. Keep character names out of `name` and `<desc>`; store "Lin Xiao's watch" as an `<alias>`.
- **Function and story facts:** design backward from use; state what the audience must recognize, what action the prop enables and what state change drives the scene. Check earlier character/location designs for the same object before inventing one; do not let art decide unrevealed content (the content of an unknown letter's text).
- Preserve exact story text, numbers, logos, engraving and marks character for character; write blank surfaces rather than vague text, and keep numbers in the same notation as script and asset table.
- **Construction and scale:** give overall size and approximate weight as known facts or proposed design targets, then the parts that make the action work: grip positions, openings, lids/hinges/latches, connections, edge thickness, capacity, rigid/flexible parts and text/label area.
- Fix recurring dimensions affecting recognition or handling, name materials/craft compatible with era/place/operation, and mark proposed dimensions, weight or capacity as proposals, not script facts or readings from uncalibrated stills.
- **Handling anchor:** name who holds what, where each finger/palm contacts, carried orientation, one/two-hand support, and where the weight rests before and after transfer.
- Match grip to structure: fingers curl around or through an open loop while a palm supports a flat base; never force a whole hand through a small loop or solid body, and a heavy vessel needs a second hand or surface. One hand holds one thing unless a combined grip is shown.
- For a shared prop, state both contacts and weight transfer: the receiver supports before the giver releases; after an obvious release, the next pose opens after release.
- **Persistent details and states:** put wear where use happens, not evenly spread scratches; keep color, material, chips, repairs and missing parts as persistent identifiers across shots, and keep base surface color on the prop asset rather than shot light or grade.
- Create variants only for story-changing states (intact/damaged, full/empty, open/closed, wet/dry, clean/soiled, repaired/lost), written from the previous state and carrying forward still-valid damage; one image per state, no overwriting. Momentary handling or pose is not a variant.
- **Prop sheet:** use the 2×2 sheet (front, right side 90°, back, structure/material detail) or the confirmed project layout; keep identity, scale, material, color and state identical across views, and let the detail panel enlarge existing structure without inventing parts.
- Use a neutral clean background and even product-style light with the object standing alone, otherwise shots inherit flat studio light, grids, or neutral backdrops.
- The prop sheet owns shape, scale, material and state, not placement, holder or background/light; in the shot state real size (known/proposed), hand contact/orientation and relation to a body landmark or same-depth object.

### Visual style

- **Axis locking:** a word, image or reference is a pointer, not a style. Write one observable value for each of the four required axes — `Medium and realism`, `Palette`, `Material and texture`, `Lighting contrast` (contrast and softness only) — plus `Shape and line` for a non-realistic project and an optional positive `Boundary`.
- The style text must still make sense after the pointer is removed.
- **Positive boundaries:** use one project language and state the desired look positively rather than listing what to avoid, because negatives pull unwanted concepts into every asset. Keep story characters, locations, props, dialogue, plot, composition, camera habits and light direction, time of day or weather out of style text.
- Palette may be fixed as proportion plus real color names, and proportions are proposed design targets, not measurements read from uncalibrated stills.
- **Style entity under `entities/`:** the full style-determination, confirmation and freezing procedure is owned by `workflow` reference `references/globalStyle.md`; use it for production sign-off. Use a user `@template` if supplied, otherwise `style/art-direction` via `read_template`; its lines fill `bible`.
- **Two variants:** save the approved text under `entities/<style-id>.xml` per `protocol/entity`. `default` holds a one-sentence short cue (at most about 40 Chinese characters) and the approved style image; `bible` holds the axis lines and no media, for sign-off, drift diagnosis and the confirmation image.
- Confirm authorization before computing a style confirmation image, revise text and regenerate that one image rather than rolling variants, and let the user adopt.
- **Reference it:** every asset prompt starts with `@{<style-id>}`; only the confirmation image uses `@{<style-id>/bible#desc}`, and retouching uses neither. Never paste style paragraphs or scatter rules into notes.
- Style decides enduring rendering and palette — not a shot's key light source, elevation, shadows, exposure priority, allowed highlights or time-of-day cast, which belong to `shot-craft` and the location's real sources.
- A style reference owns texture, line, tone, grain and grading treatment, not identity, gear, blocking, action, optics or light direction. For night or unusual light, keep the style treatment and change lighting facts rather than restyling the film for one scene.
- In shots preserve medium, line, proportions, palette relationships, material response and finish, changing only framing, action, light and scene color ratios. If something drifts, fill an empty axis or remove a contradictory value instead of adding synonyms; fix identity or blocking at its own layer.

## Default Templates

If the user supplied `@template:` blocks, follow them. Otherwise load applicable templates with `read_template`: `character/profile`, `character/variant-state`, `sheet/character-turnaround`, `portrait/front-closeup`, `lighting/studio-neutral`, `location/scene-design`, `framing/location-establishing`, `prop/design`, `sheet/prop-2x2`, `style/art-direction`, `voice/profile`.

## Compute and adoption

Before handoff, run `check_creative_document` on each new or changed entity XML (`entities/*.xml`) and on the node files: it finds character names left in location, prop and style text that is easy to overlook by reading.

Confirm compute-consuming image batches with the user before generating. Node creation, execution and adoption never write `entities/**/*.xml`; adoption remains the user's choice. Only an explicit user-confirmed save action copies the chosen image into `media/imports/` and updates the target variant.

## Example

```xml
<image-gen id="alice-winter-sheet" name="Alice Winter Sheet">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="alice/default#image" />
  </inputs>
  <prompt>@{film-style} @{alice/winter#desc} Horizontal character reference sheet: head close-up, front full body, right-side 90° full body and back full body of the same woman; consistent face, build and winter clothing; hands empty; neutral gray background.</prompt>
</image-gen>
```
