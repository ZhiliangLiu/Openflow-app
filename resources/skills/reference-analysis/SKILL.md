---
name: reference-analysis
description: 'Inspect actual reference images, assign visual roles and resolve conflicts.'
metadata:
  version: "1.0.0"
  displayName: Reference analysis
  author: Openflow
---

# Reference analysis

Use when reference images or video frames are supplied or named, before choosing references, designing assets, blocking a shot, writing a prompt, or checking continuity. This skill owns what the actual pictures show and which source owns each visual fact. Viewing is read-only: it does not bind generation inputs and does not start generation.

## Method

1. **Inspect actual pictures by address.** Call `view_reference`, for example:

   ```json
   {"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]}
   ```

   `references` takes 1–8 unbraced semantic addresses (no `@{}`); `canvas` is required for local nodes. It accepts entity/variant addresses, adopted outputs, `media:imports/...`, and frame selectors `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%`. Use `#at=<percent>` before timing is known. The result contains ordered labelled images with source address, actual frame index/time and video facts where available, explicit per-item omissions, and refers back for duplicates. Open the returned images yourself. If an item is omitted or unreadable, record the gap; never describe an image from an ID, name, description, filename or metadata.

2. **Separate facts, unknowns and requested edits for every address.** Keep three columns or lists:

   - **Observed facts**: only what is visible — screen side, pose, gaze, hand contacts, wardrobe state, objects, landmarks, framing, number of views, light direction, color, readable text.
   - **Unknowns/omissions**: occluded side, off-frame space, hidden hands or structure, unreadable marks, motion/time, missing media. Do not fill these from expectation.
   - **Requested edits**: what the user or brief asks to change. Never report an edit as an observed fact.

   | Address | Observed | Unknown/omission | Role owned |
   |---|---|---|---|
   | `alice/winter#image` | charcoal wool coat, cream turtleneck, low bun, mole under left eye | hands empty; neutral sheet pose | current identity and wardrobe |
   | `media:imports/cafe-ref.png` | counter along back wall, window table, entrance at street end | off-frame storeroom | room layout and landmarks |

3. **Let the target variant take precedence.** If an address names `entity/variant` (for example `alice/winter#image`), inspect that variant first. Its media and description are authoritative for its state and override `default` for anything changed there. Use `default` only for unchanged identity or shared features. If target and default disagree, the variant owns the changed state; do not "correct" it back to default. If the target variant has no usable media or is omitted, state that gap; a text description tells you what to look for, not what a picture visibly contains.

4. **Assign one owner per attribute.** Give each attribute needed by the task exactly one owning reference, and give every other reference an explicit exclusion in prose. Typical ownership:

   | Attribute | Owner | Must not supply |
   |---|---|---|
   | face, age, build, identity anchors | target character reference | camera, pose, room, shot light |
   | current wardrobe, injuries, carried state | target variant or explicitly chosen state reference | changed identity features |
   | room geometry, materials, landmarks, source locations | location reference | camera angle, cropping, people, action |
   | prop structure, scale, material, persistent detail | prop reference | where it is placed, who holds it |
   | pose, action, contact, eyeline | shot blocking or opening-frame reference | neutral sheet pose, alternate poses |
   | camera position, lens, framing | shot prompt | reference photo framing |
   | light direction, exposure, shadows | shot lighting plan and location light sources | sheet studio light or scene color cast |
   | art direction, line, texture, grade | style entity/reference | identity, geometry, blocking |

   When two references could supply the same attribute, choose one and make the other's role exclusion explicit. Priority for real conflicts: the user's current instruction, then target variant for its state, then identity > space and action > optics and light > style. Do not average conflicting references. If neither source clearly wins, state the conflict and ask which is canonical.

5. **Read sheets without inheriting the sheet.** A turnaround, multi-view or 2×2 sheet is one identity or object from several views, not several people/objects and not a scene. Ignore sheet annotations: labels, numbers, grids, dimension lines, arrows, swatches, captions and watermarks. Do not carry the sheet background, framing, neutral pose, even studio light or panel layout into a shot. Character sheets own appearance, not room/pose/camera/light; location sheets own space, not camera/people/action; prop sheets own the object, not grip or placement.

6. **Check reference quality and repair the source.** Find the specific defect before writing around it:

   | Problem | Fix |
   |---|---|
   | blur, motion blur or closed eyes in a video frame | inspect another selector (`#at=`, `#f=`, `#t=`, `#first`, `#last`) or ask for a sharper source; do not use an omitted/blurred face as identity |
   | crop or occlusion hides face, hands or structure | use another view/variant/address or mark the detail unknown; never invent hidden parts |
   | target variant missing or omitted | report the omission; only substitute another variant if the user or context permits it, and label what it changes |
   | panels disagree on identity or structure | treat as a conflict, identify the canonical approved/adopted image, ask the user; do not merge panels |
   | text, watermark or annotation overlaps the subject | prefer a clean image/selector; if unavoidable, flag it and do not copy the annotation as content |
   | conflicting light or color casts across references | assign one lighting owner; read base colors from assets and light from the shot/location, not from the cast |
   | low resolution, heavy stylization or multi-view sheet when a single subject is needed | state the limit and request a replacement or use the correct single view; generation cannot restore unseen detail |

   Fix order: choose a better provided selector/variant, assign clear ownership and exclusions, request a replacement source, and only after explicit compute approval regenerate or re-anchor. Inspect the actual new result before claiming the defect is fixed.

## Short example

Fictional `episode01`; identifiers are illustrative. `view_reference` returns:

- `alice/winter#image`: Alice in a winter coat; neutral sheet pose on grey. Owns identity and current wardrobe, not pose or backdrop.
- `shot07#at=80%`: at the shown frame Alice is screen left with her right hand on the cup handle; Bob is screen right with his left palm under the cup base. Owns the late-shot contact state, not Alice's face if she is turned away.
- `shot07#last`: returned as an omission or too blurred — recorded as unknown, not used for likeness.

The user asks to "change her scarf to red". Record that as a requested edit. If no scarf is visible in the inspected picture, mark the scarf unknown rather than claiming it exists in the reference.

## Pitfalls

- Describing a reference from its name, description, filename or metadata without inspecting the returned image.
- Treating an omitted item, hidden hand or off-frame space as seen.
- Using `default` when the address names a variant, or letting `default` overwrite a variant's current state.
- Letting two references own the same attribute, or silently averaging conflicting panels.
- Inheriting a character sheet's backdrop, pose, studio light or grid, or copying its labels.
- Reporting a requested edit as an observed fact in the source image.
- Confusing `view_reference` inspection with binding a generation slot.

## Checks

- [ ] Every named or candidate reference was inspected; omissions and unreadable details are listed.
- [ ] Each address has observed facts, unknowns and requested edits kept separate.
- [ ] Target variant precedence is respected; missing target media is reported, not faked.
- [ ] Each attribute has one owner and non-owners have explicit exclusions.
- [ ] Sheet annotations, backdrop, panel layout and studio light are ignored.
- [ ] Quality defects have a concrete source fix; no unseen detail is filled in.
- [ ] No binding or generation was claimed from viewing alone.
