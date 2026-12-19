---
name: spatial-composition
description: 'Control relative scale, perspective, depth, occlusion and contact in a frame.'
metadata:
  version: "1.0.0"
  displayName: Spatial composition
  author: Openflow
---

# Spatial composition

Use when laying out a frame or diagnosing a confusing, flat, floating or inconsistent image: who stands where, what overlaps what, how large things are, how a space projects onto the camera, and how a reframed shot keeps the same world. Camera choice, lens and movement belong to `cinematography`; staging actions and shared-object contact belong to `character-blocking`; full shot planning belongs to the `workflow` reference `references/methods/shotDesign.md`.

## Method

1. **Name the frame's viewing task.** State what the audience must see at once in this frame — for example "Alice's right hand on the cup handle and Bob's left palm under its base at the same moment" — then choose what must be visible, foreground/midground/background layers and the main reading path. Do not start with decorative symmetry; composition must make the action, relationship or information readable. When two things must prove a relationship, keep both in frame rather than cutting away the hands.

2. **Keep three axis systems distinct.** Every spatial instruction should make clear which system it uses:
   - **World/space axes**: anchored to the room and landmarks — "at the entrance", "toward the window", "on the street side of the counter".
   - **Anatomical axes**: the character's own body — "his right hand", "over her left shoulder", "behind his back". Never write an ambiguous "left hand" for a person.
   - **Camera/frame axes**: the image itself — frame left/right, upper/lower, foreground/background, nearer/farther from camera. "Screen left" is not a person's left hand, and a reverse angle changes frame left/right while world positions stay fixed.
   Place bodies and props in world axes first, attach anatomical parts to them, then convert to frame axes for this camera. When giving a camera position relative to a subject, combine an anchor with the subject's own side ("at the counter end, on Alice's front right").

3. **Control perspective, relative scale and depth.** Fix the camera's height/direction and the horizon implied by the space; keep verticals and vanishing relationships coherent on the ground plane. State each subject's depth layer and distance; an object nearer the camera appears larger, and two things at different depths must be compared by their stated distances rather than screen height. Use the scale trio — real size, share of frame, and a same-depth comparison object with a body landmark — for people with locations/props; follow the `workflow` reference `references/methods/shotDesign.md#8-scale` for the full scale rules and real-size table rather than duplicating it here. A wide lens expands nearby space and can distort faces; a long lens compresses layers; choose perspective by what must be read. A character reference's close-up never means the person should fill the shot; a location reference's framing never sets the shot's scale.

4. **Make contact and support explicit.** Every touch needs a contact point and a physically plausible surface: feet on the floor, palm under the cup base, fingers around the handle, object resting on the table, back against the wall. State who bears weight and how support changes (before, during and after a transfer). Check that hands belong to visible arms, fingers do not pass through props, nothing floats or clips, and a person's center of gravity matches the pose. Occlusion may hide a limb intentionally, but the stance must still read as possible. One prop stays one object with one position unless a visible action moves it.

5. **Use occlusion, sightlines and separation deliberately.** Decide what is in front of what and what it hides. Keep faces, hands and key props free of accidental occlusion when they carry the information; use foreground occlusion only when it frames or motivates depth. Avoid merged silhouettes, a foreground object growing from a head, or overlapping people who look like one body. Check eyelines and facing: the gaze target, torso direction and head turn each point to a stated place/person, and sightlines are not blocked by walls or furniture. State how many people are in frame if extras could appear from a reference.

6. **Verify reachable paths and room to move.** Mark positions and distances from landmarks: who can reach the cup, table, door or other person in one step/arm reach; leave a clear, traversable route for approach, retreat, handoff or exit; furniture does not cut through the body. Keep the opening path and next movement inside the frame or deliberately off-screen. If a move needs more space, fix the blocking or camera rather than stretching a limb or teleporting.

7. **Reframe without rebuilding the world.** When changing shot size, cutting to another angle or moving the camera, re-project the same spatial map rather than rearranging furniture or swapping hands. State the new camera position/facing, which landmarks are now in frame, what is newly hidden or revealed, and which foreground/background layers enter or leave. On a reverse angle, recalculate frame left/right, lit side and overlapping shoulders from world positions: the table stays in the same place, but the person on frame left may become frame right. Keep anatomical handedness and injuries unmirrored unless the story changes them.

## Short example

Illustrative `episode01` cafe frame: the world map puts the window table between the counter and the left window, with a 2.4 m aisle around the actors. Alice is at frame left, three-quarters toward frame right; Bob is at frame right, three-quarters toward frame left, about 1.1 m apart, with the table edge behind the cup at waist height and the window table visible in the background. In the foreground edge, a chair back sits low and out of the way of the hands. Alice's **right** hand grips the cup handle with her thumb on top; Bob's **left** palm is flat under the cup base. The cup is upright at chest height, roughly 35 cm from Alice's chest and 40 cm from Bob's, with both elbows bent and feet planted; the cup and both hands stay unobscured. A clear aisle remains behind Bob and Alice has room to step back from the table before either releases the cup.

If the next shot cuts to a reverse view, the table and windows remain in the same world positions, but frame left/right, foreground chair and the side of each face visible to camera are recalculated from the new camera.

## Pitfalls

- Mixing up "his left hand", "frame left" and "the left side of the room".
- Placing furniture or doors differently in consecutive shots or after a reframe; mirroring hands/injuries on reverse angles.
- Floating bodies or props, hands passing through objects, or no stated support for a shared object.
- Comparing sizes only by screen height when subjects are at different depths; letting reference framing set scale.
- Cropping out the hands/prop that carries the relationship, or hiding a key face behind an accidental occluder.
- Giving positions without depth layers, distances or a ground plane; teleporting across an unreachable path.
- Inventing a lens result that contradicts the perspective; relying on vague "nearby/beside".

## Checks

- [ ] The viewing task and must-see relationship are stated before layout.
- [ ] World anchors, anatomical sides and frame axes are unambiguous; reverse views remap frame sides.
- [ ] Scale anchor trio or same-depth comparison holds; distances/depth layers are explicit.
- [ ] Every contact/support point is stated and physically possible; no clipping or floating.
- [ ] Occlusion preserves key faces/hands/props; eyelines and sightlines land on stated targets.
- [ ] Paths and reach are clear, with room to move and no extra people.
- [ ] Reframing re-projects the same map and reveals/hides content deliberately.
