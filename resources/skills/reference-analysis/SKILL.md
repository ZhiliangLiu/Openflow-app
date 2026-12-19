---
name: reference-analysis
description: 'Inspect actual reference images, assign visual roles and resolve conflicts.'
metadata:
  version: "1.0.0"
  displayName: Reference analysis
  author: Openflow
---

# Reference analysis

Use when reference images or video frames are supplied or named, before choosing references, designing assets, blocking a shot, writing a prompt, or checking continuity. Owns what the actual pictures show and which source owns each visual fact. Viewing is read-only: it does not bind inputs, generate or adopt.

## Inspect actual pictures by address

Call `view_reference` with 1–8 unbraced semantic addresses (no `@{}`) and `canvas` for local nodes, for example `{"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]}`. Entity/variants, adopted outputs, `media:imports/...` and selectors `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%` are accepted; use `#at=<percent>` before timing is known and `#t=`/`#f=` once facts give timing. Results are ordered labelled images with source address, actual frame index/time, available video facts, explicit omissions and duplicate references. Reuse an image already visible and correctly mapped; re-inspect only if changed, missing, removed or ambiguous. If an image is not attached or its handle is unavailable (`image_id` missing or `lookup="view_reference"`), inspect the actual selected variant/media/frame with read-only lookup and record any omission. Never describe an image from an ID, name, description, filename or metadata: those are claims, not evidence of the picture.

## Observed, unknown and ownership

For each address record **observed** only what is visible (screen side, pose, gaze, contacts, wardrobe state, objects, landmarks, framing, views, light direction, colour, readable text), **unknown/omission** (occluded side, off-frame space, hidden hands/structure, unreadable marks, motion/time, missing media), and **requested edit** (never report it as observed). Give relative landmarks and observed direction/colour; never report exact measurements, weights, cm, lux/K or ratios from an uncalibrated still as facts — mark script values and proposed design targets as such.

Let the target variant take precedence: inspect a named `entity/variant` first; its media/description own its state and override `default` for changed things. Use `default` only for unchanged identity/shared features and never "correct" a variant back to default; if target media is missing or omitted, state the gap because text says what to look for, not what a picture contains.

Assign one owner per attribute and give others explicit exclusions. Conflicts resolve by current user instruction, then target variant for its state, then identity > space and action > optics and light > style. Never average conflicts; if neither source wins, ask which is canonical.

| Attribute | Owner | Must not supply |
|---|---|---|
| face, age, build, identity anchors | target character reference | camera, pose, room, shot light |
| current wardrobe, injuries, carried state | target variant or chosen state reference | changed identity features |
| room geometry, materials, landmarks, source locations | location reference | camera angle, cropping, people, action |
| prop structure, scale, material, persistent detail | prop reference | placement, holder |
| pose, contact, eyeline, camera, framing | shot blocking, opening still or shot prompt | sheet pose, reference-photo framing |
| light direction, exposure, shadows, grade, art direction | shot lighting plan/location sources and style entity | sheet light, identity, geometry, blocking |

## Sheets and quality

Read a turnaround, multi-view or 2×2 sheet as one identity/object from several views, not a group or scene. Ignore annotations (labels, numbers, grids, dimension lines, arrows, swatches, captions, watermarks) and do not carry backdrop, framing, neutral pose, even studio light or panel layout into a shot. Character sheets own appearance, location sheets space, prop sheets the object — not grip or placement.

Reuse a visible correctly mapped selector/variant/image before asking for a missing picture; generation cannot restore unseen detail. Blurred frame/closed eyes/motion blur → inspect another visible selector (`#at=`, `#f=`, `#t=`, `#first`, `#last`) or reuse a sharper source and never use a blurred face as identity. Crop/occlusion → reuse another visible view/variant or mark unknown and never invent hidden parts. Missing/omitted target variant → report it and substitute another variant only with permission, labelled. Panels that disagree on identity/structure → identify the canonical approved/adopted image, ask, never merge. Text/watermark/annotation over subject → prefer a clean selector and flag if unavoidable. Conflicting light/colour casts → keep one lighting owner: base colours from assets, light from shot/location, not cast. Low resolution, heavy stylization or multi-view sheet for one subject → state the limit and reuse a correct single view if available, else request replacement. Fix in order better visible selector/variant → explicit ownership/exclusions → replacement request only if none exists → regenerate/re-anchor only after explicit compute approval, then inspect the new result before claiming a fix.

Pitfalls: describing from name/description/filename/metadata; claiming inspection without viewing; treating omitted/hidden/off-frame details or guessed measurements as facts; using `default` over a named variant; averaging conflicts; letting two references own one attribute; copying a requested edit as observed; carrying sheet artifacts or studio light into shots; asking for missing pictures before reusing a visible correctly mapped image; confusing read-only viewing with binding, generation or adoption.
