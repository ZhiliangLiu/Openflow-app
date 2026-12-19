---
name: character-blocking
description: 'Plan staging, eyelines, reachable paths and interactions between actors.'
metadata:
  version: "1.0.0"
  displayName: Character blocking
  author: Openflow
---

# Character blocking

Use when staging one or more actors in a scene, planning where they stand and look, staging a handoff or shared object, setting an opening pose, or repairing a shot where people float, teleport, face the wrong way or block the action. Blocking works inside the spatial map from `environment-design` and `spatial-composition`; camera coverage is chosen with `cinematography`; facial acting is handled by `performance-direction`; motion weight and timing by `motion-design`.

## Method

1. **Place bodies in the world before the frame.** Start from the scene's spatial map and landmarks. For every actor present, write the seven blocking facts: world position anchored to a landmark, screen/frame position, distance to landmarks and other actors, torso facing, gaze/eyeline target, movement direction, and depth layer (foreground/midground/background). Add posture, weight distribution, both hands and what each hand is doing. Use the distance zones in the `workflow` reference `references/methods/shotDesign.md` section 6 as starting values; a change in distance is a change in beat. Write torso facing and gaze separately ("torso toward the window; eyes on Alice") because the model tangles them when combined.

2. **Stage the interaction as contact, not proximity.** Define who initiates, who receives, and the order of change. For a hand task, name the hand, the contact point on a real object, and the support: "Alice's right hand closes around the cup handle, thumb on top; Bob's left palm stays flat under the base until Alice's grip takes the weight." For two actors sharing an object, write both contacts, the object's orientation and height, the shared weight, and when/where release happens. Keep props single and countable; hands must reach them by arm length and step distance, not by stretching or crossing through a torso. At most one primary hand action and one secondary action per actor in a shot; give the non-speaking or secondary actor a specific small action/listening behavior so they do not freeze.

3. **Make eyelines and reactions land on a target.** Write gaze as start → route → landing point: a person, off-screen left/right, an object or the camera; choose one convention per shot. Eyeline angles should match the target's height and distance (looking at a shorter person or a low cup is not looking level at the horizon). Have the listener react after the other person starts and before the line/action ends where dialogue applies; stagger reactions in groups. Keep the axis side chosen by `cinematography`: who is consistently frame left/right and which way they face; a reverse shot changes the camera view, not the real positions.

4. **Keep light consistent across the staged bodies.** A single motivated spatial light direction governs both actors and the shared prop. If the window is frame left, both faces and the cup receive light from that side and shadows fall in the same direction; do not flip the key to make each actor prettier. Check that one actor or a foreground object does not block the key light or hide the other actor's hands/face unless that occlusion is deliberate. If a face must read in shadow, use an existing bounce or move the blocking relative to the source rather than adding a second key; lighting-and-color owns the actual lighting block.

5. **Set the opening pose and leave room to move.** The opening pose is the state at the start of the shot, before the first action beat: every person and prop the shot opens with is already in place, with clear facing, gaze, hand contacts and weight. Do not describe a completed action as the opening or hide future movement there. Leave physical clearance for the next action: reach, step back, turn, handoff, exit, camera path or furniture clearance. Check the path with actual distances (arm reach, 0.5–1 m step, aisle width); neither actor should be trapped against a wall, table or another body. State where each can move and which way the body faces while moving; if someone moves, say whether torso/head stay oriented or turn.

6. **Check the blocked frame against reality.** Before generation, inspect references for actual geometry and contacts with `view_reference`. After a still is generated, inspect the adopted opening still with `view_reference` against the intended blocking; if the image shows a different but valid blocking, reconcile the written start pose with what is actually visible rather than describing an invisible handoff. Diagnose staging defects with `visual-review`; plan weight shifts, hand contacts and object motion across time with `motion-design`. Fix the root cause in positions/clearances/contacts (or move the camera) rather than adding adjectives.

## Short example

Illustrative `episode01` cafe opening pose — two actors and one cup, consistent light, contacts and room to move:

- **World/space**: Alice and Bob stand in the cafe's clear 2.4 m aisle beside the window table; the table edge is 40 cm behind Bob's heels and the counter is 1.0 m behind Alice. Neither actor is within arm's reach of a wall or furniture, and a 1.4 m open lane remains to their side for a half-step or turn.
- **Opening pose (t = 0)**: Alice is at frame left, three-quarters toward Bob, feet shoulder-width, weight even; her right hand grips the handle of a single upright stoneware cup, thumb on top, left arm relaxed and empty at her side. Bob is at frame right, three-quarters toward Alice, left palm flat under the cup base with fingers spread, right arm relaxed. The cup is at chest height between them, about 35 cm from Alice's chest and 40 cm from Bob's; both elbows are bent, and both are already holding its weight.
- **First beat (later)**: at about 0.5 s Bob's fingers release one by one while Alice's grip takes the full weight; this release is not in the opening pose.
- **Light**: overcast window daylight from frame left lights the frame-left sides of both faces, the cup's left side and both shoulders; shadows fall consistently toward frame right. The brass pendant above the table adds only a small warm highlight on the cup rim. No light source is placed on the opposite side for either actor.
- **Eyelines**: Alice looks at Bob's eyes; Bob looks down at the cup contact point, then at Alice's hand before speaking. Camera stays on the aisle side of the line; Alice remains frame left facing right, Bob frame right facing left.

## Pitfalls

- Frame-left/right positions with no world anchor, depth layer or distance; actors teleport between shots.
- Ambiguous hands ("their hands meet") with no hand side, contact point, orientation or support.
- A shared prop floating or unsupported; both actors gripping the same spot; one hand crossing through a body.
- Blocking a route, trapping an actor against furniture, or leaving no clearance for the next step or camera path.
- Writing the action result into the opening pose, or leaving unmentioned actors/props out of frame.
- Flipping light between actors to flatter each face; shadows disagreeing on the shared prop.
- Looking off-screen without a target; combined torso+gaze directions that make bodies twist wrong.
- Using a character sheet's neutral pose or a location reference's camera angle as blocking.

## Checks

- [ ] Every actor has world position, screen position, distance, torso facing, gaze target, movement direction and depth layer.
- [ ] Both hands and contacts are explicit; shared props show support, orientation, weight and release timing.
- [ ] Eyelines land on a consistent target and reactions have an order.
- [ ] One spatial key light direction governs all actors and the prop; shadows agree.
- [ ] Opening pose is a true starting state with all openers present and the first beat separate.
- [ ] Clearances and paths allow the planned movement, turns and camera without collision or teleporting.
- [ ] Axis/screen sides are consistent; actual opening frames are inspected before video.
