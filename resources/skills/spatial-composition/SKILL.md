---
name: spatial-composition
description: 'Control relative scale, perspective, depth, occlusion and contact in a frame.'
metadata:
  version: "1.0.0"
  displayName: Spatial composition
  author: Openflow
---

# Spatial composition

Use when laying out a frame or diagnosing a confusing, flat, floating or inconsistent image: who stands where, what overlaps what, how large things are, how a space projects onto camera, and how a reframed shot keeps the same world. Camera choice, lens and movement belong to `cinematography`; staging and shared-object contact to `character-blocking`; full shot planning to `workflow` reference `references/methods/shotDesign.md`.

## Method

1. **Name the frame's viewing task.** State what must be seen at once — for example "Alice's right hand on the cup handle and Bob's left palm under its base at the same moment" — then choose visible content, foreground/midground/background layers and the main reading path. Do not start with decorative symmetry; keep both elements of a relationship in frame rather than cutting away the hands.

2. **Keep three axis systems distinct.**
   - **World/space**: anchored to room landmarks — "at the entrance", "toward the window", "on the street side of the counter".
   - **Anatomical**: the character's own body — "his right hand", "over her left shoulder". Never write an ambiguous "left hand" for a person.
   - **Camera/frame**: the image itself — frame left/right, upper/lower, foreground/background, nearer/farther. "Screen left" is not a person's left hand; a reverse angle changes frame left/right while world positions stay fixed.

   Place bodies/props in world axes first, attach anatomical parts, then convert to frame axes for this camera. Give camera position relative to a subject as an anchor plus the subject's own side ("at the counter end, on Alice's front right").

3. **Control perspective, relative scale and depth.** Fix camera height/direction and the implied horizon; keep verticals and vanishing relationships coherent on the ground plane. State each subject's depth layer and distance; nearer objects appear larger, and different depths are compared by stated distances rather than screen height. Perspective comes primarily from camera position and distance relative to subjects; lens/FOV and crop shape coverage, so wide-close and tele-full are legitimate choices when position and visible result are stated. Use the scale trio (real size, frame share, same-depth comparison object + body landmark) for people with locations/props; follow `workflow` reference `references/methods/shotDesign.md#8-scale` for full rules and real-size table. A character close-up reference never means the person fills the shot; a location reference never sets shot scale.

4. **Make contact and support explicit.** Every touch needs a contact point and plausible surface: feet on the floor, palm under the cup base, fingers around the handle, object on the table, back against the wall. State who bears weight and how support changes before/during/after transfer. Hands belong to visible arms; fingers do not pass through props; nothing floats or clips; center of gravity matches the pose. Occlusion may hide a limb intentionally, but stance must still read possible. One prop stays one object/position unless a visible action moves it.

5. **Use occlusion, sightlines and separation deliberately.** Decide what is in front of what and what it hides; keep faces, hands and key props free of accidental occlusion unless foreground occlusion frames/motivates depth. Avoid merged silhouettes, objects growing from heads, or overlaps that read as one body. State gaze target, torso facing and head turn; sightlines must not hit walls or furniture. State headcount when extras could appear from a reference.

6. **Verify reachable paths and room to move.** Mark positions/distances relative to landmarks or known measurements: who can reach cup, table, door or other person in a step/arm reach; leave a traversable route for approach, retreat, handoff or exit; furniture does not cut through the body. Keep the opening path and next move inside frame or deliberately off-screen. If more space is needed, fix blocking/camera rather than stretching a limb or teleporting; do not invent contradictory exact distances.

7. **Reframe without rebuilding the world.** When changing shot size, cutting to another angle or moving the camera, reproject the same spatial map rather than rearranging furniture or swapping hands. State new camera position/facing, landmarks in frame, newly hidden/revealed content, and foreground/background layers entering/leaving. On a reverse angle recalculate frame left/right, lit side and overlapping shoulders from world positions: the table stays put, while the person on frame left may become frame right. Keep anatomical handedness and injuries unmirrored unless the story changes them.

## Short example

Illustrative `episode01` cafe frame: the cafe has a window wall on frame left with the window table beneath it and a counter along the back wall. Alice is frame left, three-quarters toward frame right; Bob is frame right, three-quarters toward frame left. They face each other across the single upright cup, close enough for both elbows to bend comfortably, with clear floor behind each. The camera is fixed at eye level on the aisle side, medium two-shot; the table is beside them, the counter reads in the background, and no other people or foreground objects hide the hands. Alice's **right** hand grips the cup handle, thumb on top; Bob's **left** palm is flat under the cup base; both look down at the cup. The cup stays upright at chest height as one object with one position. Overcast window daylight from frame left lights the frame-left sides of both faces, hands and cup, with shadows toward frame right. For the next beat, Bob's left palm takes the weight, Alice releases the handle and withdraws toward herself (screen left), and Bob retains the cup.

On a reverse cut, the table, window and counter stay in the same world positions, but frame left/right, foreground layers and visible face sides are recalculated from the new camera.

## Pitfalls

- Mixing "his left hand", "frame left" and "the left side of the room"; moving furniture/doors between shots or reframes; mirroring hands/injuries on reverse angles.
- Floating bodies/props, hands through objects, missing support or reversed weight transfer; comparing sizes by screen height across depths; reference framing setting scale.
- Positions without depth/ground plane, contradictory distances, teleporting across unreachable paths, cropped hands/prop, hidden key faces, merged silhouettes, uncounted extras.
- Lens labels without position/distance/result; failing to reproject the world on a reframe.

## Checks

- [ ] Viewing task and must-see relationship are stated before layout.
- [ ] World anchors, anatomical sides and frame axes are unambiguous; reverse views remap frame sides.
- [ ] Perspective/scale/depth follow from camera position; scale trio or same-depth comparison holds; distances/layers are explicit without contradictions.
- [ ] Contacts/support/weight changes are explicit and possible; occlusion preserves key faces/hands/props; eyelines land; headcount is set.
- [ ] Paths/reach are clear with room to move; reframing reprojects the same map and reveals/hides deliberately.
