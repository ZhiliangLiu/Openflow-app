---
name: reference-analysis
description: 'Inspect actual reference images, assign visual roles and resolve conflicts.'
metadata:
  version: "1.0.0"
  displayName: Reference analysis
  author: Openflow
---

# Reference analysis

Use when reference images or video frames are supplied or named, before choosing references, designing assets, blocking a shot, writing a prompt, or checking continuity. Owns what the actual pictures show and which source owns each visual fact. Viewing is read-only: it does not bind inputs, generate, or adopt.

## Method

1. **Inspect actual pictures by address.** Call `view_reference`, for example `{"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]}`. Pass 1–8 unbraced semantic addresses (no `@{}`), with `canvas` for local nodes; entity/variants, adopted outputs, `media:imports/...` and selectors `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%` are accepted. Use `#at=<percent>` before timing is known. Results are ordered labelled images with source address, actual frame index/time, available video facts, explicit omissions, and duplicate references. Reuse an image already visible and correctly mapped; re-inspect only if changed, missing, removed or ambiguous. If an image is not attached or its handle is unavailable (`image_id` missing or `lookup="view_reference"`), inspect the actual selected variant/media/frame with the read-only lookup; record any omission. Never describe an image from an ID, name, description, filename or metadata.

2. **Separate observed facts, unknowns and requested edits per address.**
   - **Observed**: only what is visible — screen side, pose, gaze, contacts, wardrobe state, objects, landmarks, framing, views, light direction, color, readable text. Give relative landmarks and observed direction/color; never report exact measurements, weights, cm, lux/K or ratios from an uncalibrated still as facts. Mark script values and proposed design targets as such.
   - **Unknown/omission**: occluded side, off-frame space, hidden hands/structure, unreadable marks, motion/time, missing media.
   - **Requested edit**: what the user/brief asks to change; never report it as observed.

   | Address | Observed | Unknown/omission | Role owned |
   |---|---|---|---|
   | `alice/winter#image` | charcoal wool coat, cream turtleneck, low bun, mole under left eye; arms at sides, hands empty | hidden back/inner details; sheet pose and backdrop are not shot facts | current identity and wardrobe |
   | `media:imports/cafe-ref.png` | counter along back wall, window table, entrance at street end | off-frame storeroom | room layout and landmarks |

3. **Let the target variant take precedence.** Inspect a named `entity/variant` first; its media/description own its state and override `default` for changed things. Use `default` only for unchanged identity/shared features; never "correct" a variant back to default. If target media is missing or omitted, state the gap; text says what to look for, not what a picture contains.

4. **Assign one owner per attribute.** Give each needed attribute exactly one owning reference; give others explicit exclusions.

   | Attribute | Owner | Must not supply |
   |---|---|---|
   | face, age, build, identity anchors | target character reference | camera, pose, room, shot light |
   | current wardrobe, injuries, carried state | target variant or chosen state reference | changed identity features |
   | room geometry, materials, landmarks, source locations | location reference | camera angle, cropping, people, action |
   | prop structure, scale, material, persistent detail | prop reference | placement, holder |
   | pose, action, contact, eyeline | shot blocking or opening-frame reference | sheet pose, alternate poses |
   | camera position, lens, framing | shot prompt | reference photo framing |
   | light direction, exposure, shadows | shot lighting plan and location sources | sheet studio light or scene cast |
   | art direction, line, texture, grade | style entity/reference | identity, geometry, blocking |

   Conflict priority: user's current instruction, then target variant for its state, then identity > space and action > optics and light > style. Never average conflicts; if neither source wins, ask which is canonical.

5. **Read sheets without inheriting them.** A turnaround, multi-view or 2×2 sheet is one identity/object from several views, not a group or scene. Ignore annotations (labels, numbers, grids, dimension lines, arrows, swatches, captions, watermarks) and do not carry backdrop, framing, neutral pose, even studio light or panel layout into a shot. Character sheets own appearance; location sheets space; prop sheets the object, not grip or placement.

6. **Check quality and repair the source.** Reuse a visible correctly mapped selector/variant/image before asking for a missing picture; generation cannot restore unseen detail.

   | Problem | Fix |
   |---|---|
   | blur, motion blur, closed eyes in a video frame | inspect another visible selector (`#at=`, `#f=`, `#t=`, `#first`, `#last`) or reuse a sharper provided source; never use blurred face as identity |
   | crop/occlusion hides face, hands or structure | reuse another visible view/variant/address or mark unknown; never invent hidden parts |
   | target variant missing/omitted | report it; substitute another variant only with permission and label the change |
   | panels disagree on identity/structure | treat as conflict, identify canonical approved/adopted image, ask; do not merge |
   | text/watermark/annotation overlaps subject | prefer a clean selector; flag if unavoidable and do not copy annotation |
   | conflicting light/color casts | one lighting owner; base colors from assets, light from shot/location not cast; no exact readings from a still |
   | low resolution, heavy stylization or multi-view sheet for one subject | state limit; reuse a correct visible single view if available, else request replacement |

   Fix order: better visible provided selector/variant, explicit ownership/exclusions, request replacement only if none exists, then regenerate/re-anchor only after explicit compute approval. Inspect the actual new result before claiming a fix.

## Short example

Fictional `episode01`; IDs illustrative. `view_reference` returns:

- `alice/winter#image`: winter coat, neutral sheet pose on grey. Owns identity/current wardrobe, not pose or backdrop.
- `shot07#at=80%`: at the shown frame Alice is screen left with her right hand on the cup handle; Bob is screen right with his left palm under the cup base; both look down at the cup. Owns shared-contact state at that frame, not Alice's face if she is turned away.
- `shot07#last`: omitted or too blurred — recorded unknown, not used for likeness.

If the user asks to "change her scarf to red", record a requested edit; if no scarf is visible, mark it unknown rather than claiming it exists.

## Pitfalls

- Describing from name, description, filename or metadata; claiming inspection without viewing; treating omitted/hidden/off-frame details or guessed measurements as facts.
- Using `default` over a named variant; averaging conflicts; letting two references own one attribute; copying a requested edit as observed.
- Carrying sheet annotations/backdrop/pose/studio light into shots; asking for missing pictures before reusing a visible correctly mapped image.
- Confusing read-only viewing with binding, generation or adoption.

## Checks

- [ ] Actual visible images were inspected (or a gap reported) with address/frame facts, omissions and exactness limits.
- [ ] Observed facts, unknowns, requested edits and known/proposed targets are separate; target variant precedence is respected.
- [ ] Each attribute has one owner with explicit exclusions; conflicts are resolved or flagged.
- [ ] Sheet artifacts are ignored; defects fixed at source using reusable images first; no binding/generation claimed from viewing.
