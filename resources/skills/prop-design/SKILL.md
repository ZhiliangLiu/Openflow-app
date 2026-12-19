---
name: prop-design
description: 'Define prop scale, construction, handling and persistent details.'
metadata:
  version: "1.0.0"
  displayName: Prop design
  author: Openflow
---

# Prop design

Use when defining or revising a story-critical prop, prop variant or prop sheet, or when a shot's grip, hand contact or scale needs specifying. Design backward from how it will be used, not just how it looks. Inspect existing prop pictures before inheriting them; reuse a visible correctly mapped image first, and keep viewing separate from binding or generation.

## Method

1. **Start from function and story recognition.** State what the audience must recognize, what action the prop enables, and what state change drives the scene. A standalone asset is earned only when reused, information-carrying or completing a key interaction; a cup merely lifted in the background may stay a description. Check whether an earlier character/location design already defines the object (same shape, colour, wear) before inventing one. Write hidden evidence/secret content only after the plot reveals it; the art must not decide an unknown letter's contents.

2. **Define construction and dimensions backward from use.** Give overall size in centimeters and approximate weight as known facts or proposed design targets, then the parts that make the action work: grip positions (handle, rim, neck, trigger, base), opening/closing, lids, hinges, latches, connections, edge thickness, capacity, flexible/rigid parts, and the text/label area. Fix measurements for recurring parts affecting recognition or handling; use local coordinates or plain part names, not vague "large/small". Name materials/craft compatible with era, place and operation. Example proposed target: "Stoneware mug, 9.5 cm tall, 8 cm body diameter, 280 g empty; one loop handle with a 2.5 cm opening; small brown glaze chip on the rim opposite the handle; holds about 300 ml; no text." Mark proposed dimensions, weights or capacity as proposals, not script facts or measurements guessed from an uncalibrated still.

3. **Specify handling and grip as geometry.** Name who holds what, where each finger/palm contacts, carried orientation (upright, tilted, edge-on), one- or two-hand support, and where the center of weight rests before/after transfer. Match grip to structure: fingers curl through or around an open loop handle while the palm wraps the outside; never force a whole hand through a 2.5 cm handle opening or through ceramic; a palm supports a flat base; a heavy vessel needs a second hand or surface. One hand holds one thing unless a combined grip is shown. For a shared prop, name both contacts and weight transfer: "Alice's right hand grips the handle near the rim, thumb on top; Bob's left palm sits flat under the base and takes the weight as Alice releases the handle and withdraws toward herself (screen left); Bob retains the upright cup." Support must be physically possible from stated size/weight.

4. **Keep persistent details and wear deliberate.** Put wear where use happens (pressed button, handle edge, base, folding crease), not evenly spread scratches. Preserve exact text, numbers, logos, engraving and marks character for character in script, asset table and prompts; for unneeded text write the surface blank rather than "some text", which smears. Keep colour, material, chips, repairs and missing parts as persistent identifiers across shots. Base colour/surface belong to the prop asset; shot light, shadows and grading do not.

5. **Manage states and variants.** List the complete and story-changing states: intact/damaged, full/empty, open/closed, wet/dry, clean/soiled, repaired/lost. Change a variant from the most recent previous state, not the master, carrying forward still-valid damage/marks. One image shows one state; use a clear state name and do not overwrite the old file. Momentary handling/pose is not a prop variant.

6. **Design a prop reference sheet and shot usage.** Use the default 2×2 sheet (upper left front, upper right right side 90°, lower left back, lower right structure/material detail) or project layout; keep shape, scale, material, colour and state identical across views. The detail panel enlarges existing structures and never invents parts. Use a neutral clean background and even product-style light; no hands, people, holders, story scene, labels, rulers or watermarks. Prop text is exact copy with typeface/weight/colour or blank. A prop reference supplies shape, scale, material and state, not frame placement, holder, or sheet background/light.

7. **Anchor scale and contact in the shot.** Use the `workflow` reference `references/methods/shotDesign.md#8-scale` for same-depth size comparisons. In a shot prompt state real size (known/proposed), hand contact and orientation, and relation to a body landmark or same-depth fixed object. Take placement and holder from shot blocking, not the prop sheet.

## Short example

Illustrative `episode01` prop and staging line:

```text
Proposed prop spec (design targets, not measurements read from a still): single upright stoneware cup, 9.5 cm tall, 8 cm body diameter, 280 g empty, off-white matte glaze, one loop handle with a 2.5 cm opening, small brown chip on the rim opposite the handle, blank surface.
Staging: Alice (frame left) grips the loop handle with her right hand near the rim, fingers curled through the loop and thumb on top; Bob (frame right) flattens his left palm under the base. Bob's left palm takes the cup's weight; Alice releases the handle and withdraws her hand toward herself (screen left); Bob retains the upright cup.
```

Any sign or label with required copy follows the same rule: write exact copy and typeface/colour, or "surface blank"; never leave a vague instruction to add text.

## Pitfalls

- Omitting size, parts, opening or grip geometry; prop size drifting between shots; quoting guessed exact measurements as observed facts.
- A whole hand through a 2.5 cm loop, palm inside a solid body, unsupported heavy carry, both people gripping one spot, or release before the receiver supports weight.
- Resetting damage/marks, rebuilding a variant from the master, or treating momentary handling as a variant.
- Vague "add text", invented detail parts, hands/people/holders/labels/rulers in a sheet, or sheet light/background/placement/camera leaking into shots; trusting a sheet instead of inspecting frames.

## Checks

- [ ] Function, story recognition and state change are stated; construction, dimensions, capacity, weight and materials are specific, consistent and proposed values are labeled.
- [ ] Grip, hand side, contact, orientation and support are physically possible; a 2.5 cm loop takes fingers, not a whole hand; shared weight transfer is ordered correctly.
- [ ] Persistent marks/wear/exact text are fixed and unknown content is not invented; states are deltas from the previous state with one state per image and a new name.
- [ ] Sheet/detail invent nothing and stay clean of hands/labels; shot anchors size/contact from blocking not sheet light or placement; actual frames are inspected.
