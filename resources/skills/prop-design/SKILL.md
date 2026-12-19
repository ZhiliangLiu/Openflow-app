---
name: prop-design
description: 'Define prop scale, construction, handling and persistent details.'
metadata:
  version: "1.0.0"
  displayName: Prop design
  author: Openflow
---

# Prop design

Use when defining or revising a story-critical prop, prop variant or prop sheet, or when a shot's grip, hand contact or scale needs to be specified. Design the object backward from how it will be used, not just how it looks. Inspect existing prop pictures before inheriting them; viewing is separate from binding or generation.

## Method

1. **Start from function and story recognition.** State what the audience must recognize, what action the prop enables, and what state change drives the scene. A prop earns a standalone asset only when it is reused, carries information or completes a key interaction; a cup merely lifted in a background action may stay a description. Check whether an earlier character or location design already defines the object — same shape, colour and wear — before inventing a new one. Write hidden evidence or secret content only when the plot has revealed it; do not let the art decide an unknown letter's contents.

2. **Define construction and dimensions backward from use.** Give overall size in centimeters and approximate weight, then the parts that make the action work: grip positions (handle, rim, neck, trigger, base), opening/closing relationship, lids, hinges, latches, connections, edge thickness, capacity, flexible versus rigid parts, and the information area for labels/text. State a fixed measurement for every recurring part that affects recognition or handling, and use local coordinates or parts in plain words rather than vague "large/small". Name materials and craft compatible with era, place and operation. For example: "Stoneware mug, 9.5 cm tall, 8 cm body diameter, 280 g empty; one loop handle with a 2.5 cm opening; small brown glaze chip on the rim opposite the handle; holds about 300 ml; no text." Mark dimensions you had to propose as proposals rather than facts from the script.

3. **Specify handling and grip as geometry.** Decide which hand holds what, where each finger or palm contacts, orientation while carried (upright, tilted, edge-on), whether one hand or two support it, and where the center of weight rests before and after transfer. Make the grip match the structure: fingers pass through an open handle rather than through ceramic; a palm supports a flat base; a heavy vessel needs a second supporting hand or a surface. One hand holds one thing at a time unless the plot explicitly shows a combined grip. When two people share a prop, name both contact points and the weight transfer: "Alice's right hand grips the handle near the rim; Bob's left palm sits flat under the base; both hold the upright cup for one beat before Bob's fingers release." Hands and support must be physically possible from the stated size and weight.

4. **Keep persistent details and wear deliberate.** Put wear where use happens — a pressed button, the handle edge, the base, a folding crease — not evenly spread scratches. Preserve exact text, numbers, logos, engraving and marks character for character in the script, asset table and prompts; for text that is not needed, write the surface blank rather than "some text", which smears. Keep colour, material, chips, repairs and missing parts as persistent identifiers across shots. Base colour and surface belong to the prop asset; shot light, shadows and grading do not.

5. **Manage states and variants.** List the complete state and any story-changing states: intact/damaged, full/empty, open/closed, wet/dry, clean/soiled, repaired/lost. Change a variant from the most recent previous state, not from the master, and carry forward still-valid damage or marks. One image shows one state; use a clear state name and do not overwrite the old file. Momentary handling/pose is not a prop variant.

6. **Design a prop reference sheet and shot usage.** Use the default 2×2 sheet (upper left front, upper right right side 90°, lower left back, lower right structure/material detail) or the layout the project uses; keep shape, scale, material, colour and state identical across views. The detail panel enlarges structures that already exist — it never invents parts. Use a neutral clean background and even product-style light; no hands, people, holders, story scene, labels, rulers or watermarks. Text on the prop is either exact copy with typeface/weight/colour or blank. A prop reference supplies shape, scale, material and state, not where it sits in the frame, who holds it, or the sheet's background/light.

7. **Anchor scale and contact in the shot.** Use the `workflow` reference `references/methods/shotDesign.md#8-scale` for same-depth size comparisons. In a shot prompt, state the prop's real size, the character's hand contact and orientation, and its relation to a body landmark or fixed object at the same depth. Keep its placement and holder from the shot blocking, not from the prop sheet.

## Short example

Illustrative `episode01` prop and staging line:

```text
Prop: single upright stoneware cup, 9.5 cm tall, 8 cm body diameter, 280 g empty, off-white matte glaze, one loop handle, small brown chip on the rim opposite the handle, blank surface.
Staging: Alice's right hand passes through the handle and grips it near the rim; Bob's left palm supports the flat base. The cup stays upright between them at chest height until Bob's fingers release.
```

Any sign or label with required copy follows the same rule: write the exact copy and typeface/colour, or write "surface blank"; never leave a vague instruction to add text.

## Pitfalls

- Describing surface texture and colour while omitting size, parts, opening or grip geometry.
- Making a prop big in one shot and small in the next because no fixed dimensions were recorded.
- Writing a hand through a handle, a palm inside a solid body, or a one-hand carry that the weight/size cannot support.
- Two people sharing an object without naming both contacts or who supports the weight.
- Resetting previous damage/marks, or creating a variant from the master instead of the previous state.
- Vague "add text", invented extra parts in a detail view, or hands/people in a prop sheet.
- Letting a prop sheet dictate scene light, background, placement or camera.
- Treating a prop sheet as a guarantee that every shot will render it correctly; inspect actual frames.

## Checks

- [ ] Function, story recognition and state change are stated before surface decoration.
- [ ] Construction, dimensions, capacity, weight and materials are specific and consistent.
- [ ] Grip, hand side, contact points, orientation and support are physically possible.
- [ ] Persistent marks, wear and exact text are fixed; unknown content is not invented.
- [ ] States are deltas from the previous state with one state per image and a new name.
- [ ] Sheet layout and detail panel invent nothing; background is clean with no hands or labels.
- [ ] Shot prompt anchors real size and contact without stealing placement or light from the sheet.
