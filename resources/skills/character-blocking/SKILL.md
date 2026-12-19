---
name: character-blocking
description: 'Plan staging, eyelines, reachable paths and interactions between actors.'
metadata:
  version: "1.0.0"
  displayName: Character blocking
  author: Openflow
---

# Character blocking

Use when staging one or more actors, planning where they stand and look, staging a handoff or shared object, setting an opening pose, or repairing floating, teleporting, wrongly facing or blocking shots. Blocking works inside the spatial map from `environment-design`/`spatial-composition`; camera coverage uses `cinematography`; facial acting uses `performance-direction`; motion weight/timing uses `motion-design`.

## Method

1. **Place bodies in the world before the frame.** Start from the scene's spatial map/landmarks. For every actor record seven blocking facts: world position anchored to a landmark, screen/frame position, distance to landmarks/others, torso facing, gaze/eyeline target, movement direction, and depth layer (foreground/midground/background). Add posture, weight distribution, both hands and what each does. Use distance zones in `workflow` reference `references/methods/shotDesign.md` section 6 as starting values; a change in distance is a change in beat. Write torso facing and gaze separately ("torso toward the window; eyes on Alice") because models tangle them. Do not invent contradictory exact distances; use relative landmarks or known/proposed measurements.

2. **Stage the interaction as contact, not proximity.** Define who initiates, who receives, and the order of change. For a hand task name the hand, contact point on a real object, and support: "Alice's right hand grips the cup handle, thumb on top; Bob's left palm stays flat under the base and takes the weight as Alice releases the handle and withdraws toward herself (screen left), leaving the cup with Bob." For a shared object write both contacts, orientation/height, weighted support, and release timing; the receiver's contact supports weight before the giver lets go. Keep props single and countable; hands reach by arm length/step distance, never crossing through a torso; a whole hand never passes through a small handle loop. At most one primary hand action and one secondary action per actor per shot; give non-speaking/secondary actors a specific small listening action so they do not freeze.

3. **Make eyelines and reactions land on a target.** Write gaze as start → route → landing point: a person, off-screen left/right, object or camera; one convention per shot. Match eyeline angle to target height/distance (a shorter person or low cup is not at horizon level). Listener reacts after the other person starts and before the line/action ends; stagger group reactions. Keep the axis side chosen by `cinematography`: consistent frame left/right and facing; a reverse shot changes camera view, not real positions.

4. **Keep light consistent across staged bodies.** One motivated spatial light direction governs both actors and shared prop. If the window is frame left, both faces/cup receive light from that side and shadows fall the same way; never flip the key to flatter a face. Check that an actor/foreground object does not block key light or hide hands/face unless deliberate. For a face in shadow use an existing bounce or move blocking relative to the source instead of adding a second key; `lighting-and-color` owns the lighting block.

5. **Set the opening pose and leave room to move.** The opening pose is the state before the first action beat: every opener (person/prop) is already in place with facing, gaze, hand contacts and weight. Never describe a completed action as the opening. Leave clearance for reach, step back, turn, handoff, exit, camera path or furniture; neither actor is trapped against wall/table/body. Check reachable arm/step clearance; state where each can move and facing while moving (whether torso/head turn). Keep the stance plausible within frame without assuming cropped feet are visible.

6. **Check the blocked frame against reality.** Inspect references for geometry/contacts with `view_reference`; reuse a visible correctly mapped image first. After generation inspect the adopted opening still with `view_reference`; if it shows a different but valid blocking, reconcile the written start pose with what is visible rather than describing an invisible handoff. Use `visual-review` for staging defects and `motion-design` for cross-time weight/contact/object motion. Fix root causes in positions/clearances/contacts (or camera), not adjectives.

## Short example

Illustrative `episode01` cafe opening pose — two actors and one cup, consistent light, contacts and room to move:

- **World/space**: Alice and Bob stand on the aisle side of the cafe table, facing each other within comfortable arm reach of the upright cup; clear floor behind each allows a step or withdrawal, the counter runs along the back wall, and neither is boxed in against furniture or a wall. The cafe window is on frame left; medium framing keeps both faces and hands visible.
- **Opening pose (t = 0)**: Alice is frame left, three-quarters toward Bob, weight settled, elbows bent; her right hand grips the cup handle, thumb on top, fingers curled through the loop; left arm relaxed and empty at her side. Bob is frame right, three-quarters toward Alice, his left palm flat under the cup base with fingers spread, right arm relaxed. The single upright stoneware cup is at chest height between them, both elbows bent, both hands in shared contact; both look down at the cup.
- **Handover (later)**: Bob's left palm takes the cup's weight; Alice releases the handle and withdraws her right hand toward herself (screen left) to her side; Bob retains the upright cup. This transfer is not in the opening pose.
- **Light**: overcast window daylight from frame left lights the frame-left sides of both faces, hands, cup and shoulders; shadows fall toward frame right. The brass pendant above the table adds only a small warm highlight on the cup rim. No opposite-side light source for either actor.
- **Eyelines and camera**: both look down at the cup at opening; camera fixed at eye level on the aisle side of the line, medium two-shot, Alice frame left facing right, Bob frame right facing left.

## Pitfalls

- Unanchored frame positions, missing depth layers, contradictory invented distances, teleporting actors, flipping light between actors, or shadows disagreeing on the shared prop.
- Ambiguous hands ("their hands meet"), no hand side/contact/support, floating shared prop, both gripping one spot, a whole hand through a small loop, or release before receiver takes weight.
- Trapped routes/clearances, action result written into the opening pose, unmentioned openers, off-screen gaze without target, combined torso+gaze twisting bodies, or assuming cropped feet are visible.
- Using a character sheet's neutral pose or a location reference's camera as blocking; treating an unviewed still as matching the plan.

## Checks

- [ ] Every actor has world/screen position, distance, torso facing, gaze target, movement direction and depth layer; stance is plausible in frame.
- [ ] Both hands/contacts are explicit; shared props show support, orientation, weight and release order (receiver takes weight, giver releases, holder retains prop).
- [ ] Eyelines/targets and reaction order are consistent; axis/screen sides match.
- [ ] One spatial key light direction governs actors and prop; shadows agree.
- [ ] Opening pose is a true starting state with openers present and first beat separate; clearances allow movement without collision/teleporting; actual opening frames are inspected.
