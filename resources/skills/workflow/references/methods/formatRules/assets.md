# Asset image prompt structure

Prompt templates and slots for asset images (character sheets, scene images, prop sheets) and the style confirmation image; not for deciding which things become assets. Templates are shown in English—in a Chinese-language project, fill them in Chinese with the same slots, placeholders, and order.

## 1. General conventions

| Item | Rule |
|---|---|
| Style | Start with the semantic style reference—`@{<style-id>}`, or `@{<style-id>/<variant>}` for an image-type variant—that this image needs ([style selection](#style-selection-by-image-type)); the compiler expands the style description and binds its style image when available. Never paste style text or use a canvas style node. In a file with several images, every image repeats its own semantic reference; no "same as above" |
| Placeholders | `{…}` is required; delete any line marked "fill only when there is a real reference" when there is no reference |
| References | Semantic `@{...}` references to Library entities, variants, or same-canvas nodes; never documents or sections. Only existing references; never hand-write model-native markers |
| Wording | Literal visual language only: shape, proportion, colour, material, texture, light, surface; no metaphors, similes, idioms, chengyu, or literary epithets; a noun appears only when that object belongs in frame; replace abstract quality words with concrete light, lens, or material choices. See the image-prompting literal visual language table |
| Generation parameters | Model, ratio, resolution are platform settings; choose reference mode by actual capability |
| Text and annotations | Apart from actual text or patterns the story needs, write no explanatory text, watermarks, or dimension annotations |
| Numbers in the image | Phone numbers, license plates, house numbers, building numbers, tracking numbers follow the story, in the same form as the asset table and script |
| Single-episode characters | Only single-episode characters appearing in more than two segments get images; include the episode number in the name (e.g. "Customer - Episode 1") and create no Library entity |
| Length | One asset, one goal; about 150–300 Chinese characters in a Chinese-language project (equivalent concise length elsewhere) |

### Style selection by image type

Style text is frozen in a Library style entity (`entities/<style-id>.xml`), one axis per line. Select the axes this image delivers; if a variant holds those lines, reference `@{<style-id>/<variant>}`; with only the default variant, use `@{<style-id>#desc}` for description text or `@{<style-id>}` when the style image should also bind. A paragraph counts as one line per sentence. Match line prefixes to the axis names in [determining the style](../../globalStyle.md) section 1, or match by content when there are no prefixes. This table selects; it is not prompt text—take style from the Library style entity, never from here.

| Image type | Style axes | Basis |
|---|---|---|
| Character reference sheet / front portrait close-up | Medium and craft, Realism, Shape and line, Body proportions, Palette, Material and texture, Finish, Boundary | Delivers identity and inherent material color; the sheet's light is fixed by `lighting/studio-neutral`, so the film's light axis would fight it ([asset design](../assetDesign.md) 4) |
| Scene main view | Medium and craft, Realism, Shape and line, Palette, Light and shadow, Material and texture, Space and composition, Information density, Finish, Boundary | Delivers space and base light; camera position and shot size are written in this prompt ([asset design](../assetDesign.md) 4) |
| Prop 2×2 | Medium and craft, Realism, Shape and line, Palette, Material and texture, Finish, Boundary | Product-photography light, so no light axis ([asset design](../assetDesign.md) 4) |
| Variant | The axes of its base type | A variant follows its asset template (section 6) |
| Retouch | None | The four-line template already names what stays; a style reference only makes the model resample (section 6) |
| Style confirmation image | All lines | It is the style sample itself ([determining the style](../../globalStyle.md) 8) |

For an unlisted type, select axes by what the image must deliver using the Basis column; do not copy a whole row when only part applies or fall back to the whole block. When stored text has no axis names, match each line by what it describes; when one line covers more than one axis, keep the whole line rather than cutting it to a smaller axis.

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

Layout constraints: close-up keeps the complete head down to around the collarbone; the three full-body views keep top of head, body, limbs, and feet without cropping; views do not occlude one another. If both blank-expression and smiling close-ups are needed, make a separate image and write "the same teeth and jaw".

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

One image, one location; when a location is too wide, write "this image shows only this part of it". For a four-direction reference sheet, follow the layout the user confirmed.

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

A detail close-up enlarges only structures that actually exist; the prop stands alone, without people, arms, or a holding pose.

## 6. Variants and retouching

A **variant** follows its asset template: reference the actual image of the most recent state with `@{<entity-id>/<variant>}`; put unchanged items in the preserved list, including still-valid injuries and damage; put clothing, object, or state changes in the changed list. If the base image is missing, state "reference pending" and do not pretend image-to-image.

**Retouching** (change only one place) uses four lines:

```text
Goal: {one sentence}.
Change only: {this one place, described precisely}.
Strictly preserve: face and identity, hair, moles and accessory positions, pose, composition, clothing and props, background, light direction, color grading, grain.
Change only {repeat this one place}, everything else exactly the same.
```

Changing two or more places, or composition, identity, or shot size, goes back to the template and rebuilds the whole sheet.

## 7. Do not put in the body

| Content | Handling |
|---|---|
| Model, ratio, resolution | Platform settings |
| Performance, camera movement, dialogue | Belongs in the video prompt, not the asset image |
| Design reasoning, provenance | Keep in the asset table |
