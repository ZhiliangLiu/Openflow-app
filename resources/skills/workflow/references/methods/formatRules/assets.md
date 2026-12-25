# Asset image prompt structure

Prompt templates and slots for asset images (character sheets, scene images, prop sheets) and the style confirmation image; not for deciding which things become assets. Templates are shown in English—in a Chinese-language project, fill them in Chinese with the same slots, placeholders, and order.

## 1. General conventions

| Item | Rule |
|---|---|
| Style | Start with `@{<style-id>}` ([style reference](#style-reference)). Never paste style text or use a canvas style node. In a file with several images, every image repeats the reference; no "same as above" |
| Placeholders | `{…}` is required; omit the conditional reference line described for each template when there is no real reference |
| References | Semantic `@{...}` references to Library entities, variants, or same-canvas nodes; never documents or sections, and never hand-write model-native markers. See `protocol/mentions`. Reference-sheet `<image-gen>` nodes use `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}`) for the description-only reference per `asset-design` |
| Wording | Literal visual language only; see skill `image-prompting` section "Literal visual language". Quoted dialogue is exempt |
| Generation parameters | Model, ratio, and resolution are platform settings; choose reference mode by actual capability according to the active model schema or Inspector UI |
| Positive wording | Say what fills the frame ("the image shows only the set itself"), because a named exclusion is often drawn. Exclusions such as text, watermarks or people go only in the model's dedicated negative field, when it has one |
| Text in the image | Only actual text or patterns the story needs, copied exactly |
| Numbers in the image | Phone numbers, license plates, house numbers, building numbers, tracking numbers follow the story, in the same form as the asset table and script |
| Length | One asset, one goal; about 150–300 Chinese characters in a Chinese-language project (equivalent concise length elsewhere) |

### Style reference

- An asset prompt starts with `@{<style-id>}`: it expands the short `default` cue and binds the style image at low priority, so identity and space references win.
- Retouching omits the style; the four-line template already names what stays, and a style reference only makes the model resample (section 6).
- The style confirmation image uses `@{<style-id>/bible#desc}`, because it is the sample that tests the full text ([determining the style](references/globalStyle.md) 8).

## 2. Layout (default when creating new)

| Asset | Layout |
|---|---|
| Character | One horizontal reference sheet: head close-up, front full body, right-side 90° full body, back full body |
| Scene | One spatial main view: foreground, midground, background, wide 3/4 view |
| Prop | One 2×2 reference sheet: upper left front, upper right right side 90°, lower left back, lower right detail |

Prefer confirmed layouts and old images that are good enough. Multiple views always show the same subject, with structure, material, size relationships, and state consistent across angles.

## 3. Character reference sheet

```text
{style reference} Character reference sheet, the same character as {identity or species, age or growth stage, build}.
Appearance anchors: {outline, build, head features, skin or fur, color scheme, clothing and necessary identifying objects}.
Arranged horizontally in one frame: head close-up, front full body, right-side 90° full body, back full body.
Identity and state consistent across views, full-body scale consistent, {applicable body structure} complete from head to feet, clear space between views.
{natural static pose}, neutral expression, both hands open and empty, {plain background and even soft lighting or flat-fill method matching the style}.
Confirmed clothing, emblems and {necessary text or patterns} shown exactly; the image shows only this one character's reference sheet on the plain background.
```

Replace `{style reference}` with `@{<style-id>}`. When there is a real reference, add one line citing its semantic `@{...}` address and stating exactly which confirmed content changes and which parts are preserved; in an `<image-gen>` prompt, use `@{<entity>#desc}` for the referenced Library asset and follow `asset-design` and `protocol/mentions`.

Layout constraints: close-up keeps the complete head down to around the collarbone; the three full-body views keep top of head, body, limbs, and feet without cropping; views do not occlude one another. If both blank-expression and smiling close-ups are needed, make a separate image and write "the same teeth and jaw".

## 4. Scene main view

```text
{style reference} Scene main view: {location type and setting: interior or exterior, geographic or architectural type, era}.
Foreground: {elements entering the space}; midground: {central open area and fixed objects}; background: {boundaries and distant structures}.
Spatial relationships: {entrances and exits, passages, stable landmarks and necessary relative positions}, with {open floor area and clear sightlines}.
Materials and visuals: {materials, color scheme, real surface marks}; fixed light sources: {windows, doorways, lamps and where they sit}, one key light source, one shadow direction.
Single-frame main view, wide 3/4 view, {observation height and direction}, clear structure; the space stands empty and still, and the image shows only the set itself.
```

Replace `{style reference}` with `@{<style-id>}`. Write the location type instead of the entity name: a name such as "Lin Xiao's bedroom" puts a person into the picture. Time of day and weather enter only for a variant that changes them. When there is a real reference, add one line citing the semantic `@{<location-id>}` address to preserve layout and materials, stating which time of day, state, or viewpoint changes; follow `asset-design` and `protocol/mentions` for the `@{<entity>#desc}` convention.

One image, one location; when a location is too wide, write "this image shows only this part of it". For a four-direction reference sheet, follow the layout the user confirmed.

## 5. Prop assets

```text
{style reference} Prop asset, the only object is {object category, form, functional structure, material, color scheme, size relationships and state}.
Key structure: {functional parts, decoration, details that affect story recognition}.
Presentation: {default 2×2: upper left front, upper right right side 90°, lower left back, lower right detail close-up; replace this item when the user has confirmed another layout}.
Same structure and state across views, the whole object visible in every full view, {neutral background with soft even lighting, or flat fill matching the style}.
{actual text to preserve: exact copy + typeface, weight and color, or write "plain blank surface"}; the object stands alone, and the image shows only the object on the plain background.
```

Replace `{style reference}` with `@{<style-id>}`. Lead with the object category ("a brass pocket watch"), never with its owner. When there is a real reference, add one line citing the semantic `@{<prop-id>}` address to preserve structure, stating which confirmed state changes; follow `asset-design` and `protocol/mentions` for the `@{<entity>#desc}` convention.

A detail close-up enlarges only structures that actually exist; the prop stands alone, without people, arms, or a holding pose.

## 6. Variants and retouching

A **variant** follows its asset template; for variant deltas from the previous state, preserved and changed lists, and missing-image handling, follow `references/methods/assetDesign.md` section 7.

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

## 8. Pre-handoff self-check

Check each item before handing off, report results in the reply line by line with a basis (for example "layout: horizontal four-view present"), write "unchecked" when unsure, never write "all passed", and never paste the self-check into the prompt.

- [ ] The prompt starts with the short reference `@{<style-id>}` (the confirmation image with `@{<style-id>/bible#desc}`, retouching with none) and does not paste style text or use a canvas style node
- [ ] The confirmed layout is present with every slot required by its template; the asset is one goal at about 150–300 Chinese characters in a Chinese-language project (equivalent concise length elsewhere)
- [ ] Empty space, empty hands and a clean background are written as positive states; exclusions sit only in a dedicated negative field the model supports
- [ ] `check_creative_document` ran on the entity XML (`entities/*.xml`) and on the node prompt; errors are fixed and warnings judged
- [ ] XML source uses semantic `@{...}` for style and real references and no hand-written model-native markers; model, ratio, and resolution are set in node parameters, not the body
- [ ] A conditional reference line names the real Library reference and states which confirmed content changes and which parts are preserved
