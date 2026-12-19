---
name: character-blocking
description: 'Plan staging, eyelines, reachable paths and interactions between actors.'
metadata:
  version: "1.0.0"
  displayName: Character blocking
  author: Openflow
---

# Character blocking

Use when staging actors, planning where they stand and look, staging a handoff or shared object, setting an opening pose, or repairing floating, teleporting, wrongly facing or blocking shots. Blocking works inside the spatial map from `environment-design`/`spatial-composition`; camera coverage belongs to `cinematography`, facial acting to `performance-direction`, and motion weight/timing to `motion-design`.

## Principles

- **Place bodies in the world before the frame.** Anchor every actor to a landmark and state world position, screen position, distance to others/landmarks, torso facing, gaze target, movement direction and depth layer, plus posture, weight and both hands. Torso facing and gaze are separate facts because models tangle them. Prefer landmarks and known/proposed measurements over invented exact distances.
- **Stage interaction as contact.** Name who initiates, who receives, and the order of change. A hand task names the hand, contact point on a real object, and support; a shared object states both contacts, orientation/height, weight and release order — the receiver supports weight before the giver lets go. Keep props single and countable, keep reach within arm/step distance, and never pass a body through furniture or a hand through a small loop. Give each actor one primary hand action at most, and give non-speaking actors a small specific listening behavior so they do not freeze.
- **Make eyelines and reactions land on a target.** Write gaze as start → route → landing target: a person, off-screen left/right, object or camera; keep one convention per shot. Match eyeline angle to target height and distance. A listener reacts after the other person starts and before the line/action ends; stagger group reactions. The axis side chosen by `cinematography` fixes screen sides and facing; a reverse shot changes camera view, not real positions.
- **Keep one spatial light direction.** One motivated source governs both actors and shared props; shadows agree and key light is not flipped to flatter a face. Do not block light or hide hands/faces unless deliberate; fix shadow falls by moving blocking or using an existing bounce, not by inventing a second key. `lighting-and-color` owns the lighting block.
- **Opening pose is before the first beat.** Every opener is already in place with facing, gaze, hand contacts and weight; never describe a completed action as the opening. Leave clearance for reach, step back, turn, handoff, exit, camera path or furniture, and state where each actor can move while moving. Do not assume cropped feet are visible.
- **Check against actual references and results.** Inspect geometry/contact references with `view_reference`; after generation inspect the adopted opening with `view_reference` and reconcile the written start pose to the visible blocking instead of describing an unseen contact. Fix root causes in positions, clearances, contacts or camera rather than adjectives.

## Pitfalls

Unanchored screen positions or missing depth layers; contradictory distances; teleporting actors; flipped light between actors or disagreeing shadows on a shared prop; vague "hands meet"; no hand side/contact/support; release before receiver supports weight; trapped routes; completed action written into the opening pose; combined torso and gaze twisting bodies; using a character sheet's neutral pose or location reference's camera as blocking; treating an unviewed still as matching the plan.
