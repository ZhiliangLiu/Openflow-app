# Asset image prompt structure

Prompt templates and slots for asset images (character sheets, scene images, prop sheets) and the style confirmation image. This file covers only templates and slots, not which things should become assets. The templates below are shown in English; in a Chinese-language project, write the filled prompt in Chinese while keeping the same slots, placeholders and order.

## 1. General conventions

| Item | Rule |
|---|---|
| Style | Start the prompt with the semantic style reference — `@{<style-id>}`, or `@{<style-id>/<variant>}` for an image-type variant — that this image needs ([style selection](#style-selection-by-image-type)); the compiler expands the style entity's description and binds its style image when available. Never paste the style text or use a canvas style node. When a file holds several images, every image repeats its own semantic reference, and do not write "same as above" |
| Placeholders | `{…}` is required; for lines marked "fill only when there is a real reference", delete the entire line when there is no reference |
| References | Semantic `@{...}` references to Library entities, variants, or same-canvas nodes; never documents or document sections. Write only references that actually exist. Never hand-write model-native markers |
| Wording | Literal visual language only: describe shape, proportion, colour, material, texture, light and surface; no metaphors, similes, idioms, chengyu or literary epithets, and a noun appears only when that object belongs in the frame. Replace abstract quality words with concrete light, lens or material choices. See the image-prompting literal visual language table |
| Generation parameters | Model, ratio, and resolution are set on the platform; choose reference mode according to actual capability |
| Text and annotations | Apart from actual text or patterns the story needs to keep, write no explanatory text, watermarks, or dimension annotations |
| Numbers in the image | Write phone numbers, license plates, house numbers, building numbers, and tracking numbers according to the story, in the same form as the asset table and script |
| Single-episode characters | Create images only for single-episode characters who appear in more than two segments; include the episode number in the name (for example "Customer - Episode 1") and do not create a Library entity for them |
| Length | One asset, one goal; about 150–300 Chinese characters in a Chinese-language project (use the equivalent concise length in other languages) |

### Style selection by image type

The style text is frozen in a Library style entity (`entities/<style-id>.xml`), one axis per line. Select the axes this image must deliver; if the style entity has a variant holding those lines, reference `@{<style-id>/<variant>}`. When only the default variant exists, reference `@{<style-id>#desc}` for description text or `@{<style-id>}` when the style image should also bind. When the stored text is a paragraph, treat each sentence as a line. Match the line prefixes to the axis names in [determining the style](../../globalStyle.md) section 1; when there are no prefixes, match by content. This table is a selection key, not prompt text: take the style from the Library style entity, never from here.

| Image type | Style axes | Basis |
|---|---|---|
| Character reference sheet / front portrait close-up | Medium and craft, Realism, Shape and line, Body proportions, Palette, Material and texture, Finish, Boundary | Delivers identity and inherent material color; the sheet's light is fixed by `lighting/studio-neutral`, so the film's light axis would fight it ([asset design](../assetDesign.md) 4) |
| Scene main view | Medium and craft, Realism, Shape and line, Palette, Light and shadow, Material and texture, Space and composition, Information density, Finish, Boundary | Delivers space and base light; camera position and shot size are written in this prompt ([asset design](../assetDesign.md) 4) |
| Prop 2×2 | Medium and craft, Realism, Shape and line, Palette, Material and texture, Finish, Boundary | Product-photography light, so no light axis ([asset design](../assetDesign.md) 4) |
| Variant | The axes of its base type | A variant follows its asset template (section 6) |
| Retouch | None | The four-line template already names what stays; a style reference only makes the model resample (section 6) |
| Style confirmation image | All lines | It is the style sample itself ([determining the style](../../globalStyle.md) 8) |

For a type not listed, select the axes by what the image must deliver, using the Basis column as the rule; do not copy a whole row when only part of it applies. Do not fall back to the whole block.

When the stored text has no axis names, match each line to the axes by what it describes. When a stored style line covers more than one axis, keep the whole line: never cut a sentence down to a smaller axis.

## 2. Layout (default when creating new)

| Asset | Layout |
|---|---|
| Character | One horizontal reference sheet: head close-up, front full body, right-side 90° full body, back full body |
| Scene | One spatial main view: foreground, midground, background, wide 3/4 view |
| Prop | One 2×2 reference sheet: upper left front, upper right right side 90°, lower left back, lower right detail |

Prefer confirmed layouts and old images that are good enough. Multiple views always show the same subject, with structure, material, size relationships, and state consistent across angles.

## 3. Character reference sheet

```text
{style reference}Character reference sheet, the same character as {identity or species, age or growth stage, build}.
Appearance anchors: {outline, build, head features, skin or fur, color scheme, clothing and necessary identifying objects}.
Arranged horizontally in one frame: head close-up, front full body, right-side 90° full body, back full body.
Identity and state consistent across views, full-body scale consistent, {applicable body structure} fully preserved, no cropping, no overlap.
{natural static pose}, neutral expression, empty hands, {simple background and even soft lighting or flat-fill method matching the style}, no rim light.
{fill only when there is a real reference: reference the Library asset with its `@{...}` address, state exactly which confirmed content changes and which parts are preserved.}
Preserve confirmed clothing, emblems and any necessary text or patterns; no story scene, extra characters, held props, action sequence, unrelated explanatory text, watermark or dimension annotations.
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + identity | Style reference (`@{<style-id>}` or variant); identity or species, age or growth stage, build (no character name) |
| 2 | Appearance anchors | Outline, build, head features, skin or fur, color scheme, clothing, necessary identifying objects |
| 3 | Layout | Four views arranged horizontally |
| 4 | Consistency | Consistent identity and state, consistent full-body scale, complete body structure, no cropping or overlap |
| 5 | Pose and background | Natural static pose, neutral expression, empty hands, background and lighting, no rim light |
| 6 | Reference (conditional) | Semantic reference (`@{<entity-id>}`) source, items changed, items preserved |
| 7 | Preserve and exclude | Preserve clothing and emblems; exclude story scene, extra characters, held props, explanatory text, watermark |

Layout constraints: the close-up keeps the complete head down to around the collarbone; the three full-body views keep the top of the head, body, limbs, and feet, without cropping the head, body, or feet; views do not occlude one another. When both a blank-expression and a smiling close-up are needed, produce a separate image and write "the same teeth and jaw".

## 4. Scene main view

```text
{style reference}Scene main view: {scene name, interior or exterior, geographic or architectural type, time of day and weather}.
Foreground: {elements entering the space}; midground: {main activity area and fixed objects}; background: {boundaries and distant structures}.
Spatial relationships: {entrances and exits, passages, stable landmarks and necessary relative positions}, preserving {activity space required by the story}.
Materials and visuals: {materials, color scheme, real surface marks, and lighting or flat-fill method matching the style}, one key light source, one shadow direction.
Single-frame main view, wide 3/4 view, {observation height and direction}, clear structure; no people, human shadows, story animals, story actions or annotations.
{fill only when there is a real reference: reference the Library location with its `@{...}` address to preserve layout and materials, changing only which time of day, state or viewpoint.}
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + scene | Style reference (`@{<style-id>}` or variant); scene name, interior or exterior, building type, time of day and weather |
| 2 | Foreground, midground, background | Foreground entering elements; midground activity area and fixed objects; background boundaries and distant structures |
| 3 | Spatial relationships | Entrances and exits, passages, stable landmarks, relative positions, activity space |
| 4 | Material and visuals | Materials, color scheme, surface marks, lighting or flat-fill method; one lighting logic |
| 5 | View | 3/4 view, observation height and direction; exclude people, human shadows, story animals, story actions, annotations |
| 6 | Reference (conditional) | Layout and materials kept from `@{<location-id>}`; time of day, state, or viewpoint changed |

One image, one location; when a location is too wide, write "this image shows only this part of it". When a four-direction reference sheet is needed, follow the layout the user has confirmed.

## 5. Prop assets

```text
{style reference}Prop asset, the only object is {name, form, purpose, material, color scheme, size relationships and state}.
Key structure: {functional parts, decoration, details that affect story recognition}.
Presentation: {default 2×2: upper left front, upper right right side 90°, lower left back, lower right detail close-up; replace this item when the user has confirmed another layout}.
Same structure and state across views, complete display, no cropping, {neutral background with soft even lighting, or flat fill matching the style}.
{fill only when there is a real reference: reference the Library prop with its `@{...}` address to preserve structure, changing only which confirmed state.}
No people, hands, extra objects or story background; {actual text to preserve: exact copy + typeface, weight and color, or write "surface blank, no branding"}, no unrelated annotations or watermarks.
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + object | Style reference (`@{<style-id>}` or variant); name, form, purpose, material, color scheme, size relationships, state |
| 2 | Key structure | Functional parts, decoration, details that affect recognition |
| 3 | Presentation | Default 2×2; replace when the user has confirmed a layout |
| 4 | Consistency | Same structure and state, complete, uncropped, background and lighting |
| 5 | Reference (conditional) | Structure kept from `@{<prop-id>}`; state changed |
| 6 | Exclusions and text | No people, hands, extra objects, or story background; give exact text copy or write blank |

A detail close-up enlarges only structures that actually exist; the prop is placed on its own, without people, arms, or a holding pose.

## 6. Variants and retouching

A **variant** follows the corresponding asset template: reference the actual image of the most recent state with `@{<entity-id>/<variant>}`; put unchanged items in the preserved list, including still-valid injuries and damage from earlier; put the changed part, clothing, object, or state in the changed list. When the base image is missing, state "reference pending" and do not pretend to do image-to-image.

**Retouching** (change only one place) uses four lines:

```text
Goal: {one sentence}.
Change only: {this one place, described precisely}.
Strictly preserve: face and identity, hair, moles and accessory positions, pose, composition, clothing and props, background, light direction, color grading, grain.
Change only {repeat this one place}, everything else exactly the same.
```

To change two or more places, or to change composition, identity, or shot size, go back to the corresponding template and rebuild the whole sheet.

## 7. Do not put in the body

| Content | Handling |
|---|---|
| Model, ratio, resolution | Platform settings |
| Performance, camera movement, dialogue | Belongs in the video prompt, not the asset image |
| Design reasoning, provenance | Keep in the asset table |
