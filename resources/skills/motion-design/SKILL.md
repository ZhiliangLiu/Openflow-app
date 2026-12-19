---
name: motion-design
description: 'Plan natural action, weight shifts, hand contact and object motion.'
metadata:
  version: "1.0.0"
  displayName: Motion design
  author: Openflow
---

# Motion Design

## Scope

Plan natural, physically feasible movement inside a shot and across a handover: weight shifts, support and balance, hand and object contact, transfer of weight or possession, occlusion states, timing, and material response. This module owns body and object mechanics. Keep camera motion with cinematography and shot-continuity, expressions and dialogue reactions with performance-direction, narrative state with narrative-continuity, and model prompt syntax with video-prompting.

## Anchor to the actual opening state

- Read the current shot's story beat, its planned end state, the next shot's expected opening pose, previous events, and the last relevant appearances even if nonadjacent from the script and storyboard. When shots cross scenes or earlier appearances, recover persistent and temporary states with `read_skill narrative-continuity`.
- When an adopted opening image or first frame exists, inspect it with `view_reference` before planning movement. Pass `canvas` for local nodes and 1–8 unbraced addresses; selectors include `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%`. Use percentages before timing is known; returned labels give source address, actual frame index/time, and available video facts, with explicit omissions and duplicates referring back. For example:
  `view_reference({"canvas":"episode01","references":["keyframe07#image"]})`
- Plan from the visible opening pose, hand positions, contact, support foot, and object position in that actual image. Do not replace it with the intended text description. If no image exists, label the starting pose as planned. If the opening conflicts with the script, record the conflict and follow narrative-continuity rather than silently correcting one version.
- When continuing a previous adopted clip, start from its actual sampled ending (see shot-continuity and video-analysis), not from an assumed mid-action pose. Viewing is read-only and separate from binding media to generation; there is no persistent cache, new protocol, generation action, or UI control. Any generation or retry requires compute approval.
- Plan in time blocks, one action per block, and keep the total motion within the shot duration. State speed changes explicitly (real time throughout, or slowed only at a named impact). Leave room for editing margins as required by the workflow method `segmentationAndAssembly` (`workflow` reference `references/methods/segmentationAndAssembly.md`).

## Physically feasible movement

- **Force and contact.** Every displacement states who applies force, who receives it, and the reaction. Name at least one geometric contact point: where a hand grips the handle, where a palm supports a base, where a foot lands, where an object rests on a surface. No object moves without force, support changes, or an explicit release.
- **Support and balance.** Name the support foot or base of support when a body moves or shifts weight. Keep the center of mass plausible over the feet, respect reachable arm and leg paths and joint limits, and do not ask a body to slide, clip, or turn through a surface. Write direction and facing before, during, and after movement; "steps back" alone often turns the body first, so add facing and a body lock when needed.
- **Contact and transfer.** For a handover or shared carry, the receiving contact lands and accepts weight before the giver releases. Write shared support, finger position on the handle or base, wrist and elbow load, and object orientation during the transfer. Never let both hands release at once, let the object jump between hands, or let a grip pass through a handle.
- **Occluded states.** When a hand, limb, or object passes behind a body, frame edge, cloth, or prop, state where it is, what it supports or holds, and its pose at occlusion exit. Do not let an occluded object vanish, change hands, or reappear in a new orientation without an event.
- **Locomotion chains.** Walking: heel contact, weight transfer, hips move, forefoot push-off, body settles. Running: real ground contact, knee lift, counter-swinging arms, forward torso lean, stride variation. Carrying a heavy object: arms bear weight, wrists rotate with the mass, acceleration and deceleration follow a continuous trajectory. Write states, not vague transitions: if a movement is only "from A to B" with no mechanism chain, write the reached state instead ("already mid-draw: the gun has left the holster, the muzzle is rising").
- **Cloth and hair.** Cloth and hair lag half a beat behind the body and then settle. Do not freeze them to the torso during a fast turn or release.

## Contact and impact sequence

For a handover, collision, carry, or fight, write the five stages in order where they apply:

| Stage | What to write |
|---|---|
| Before contact | Weight transfer and wind-up of the moving limb or body; without wind-up, a hit or lift looks pasted on |
| Contact point | Exact hand, foot, base, or surface location where force transfers |
| Deformation | The pressing object, limb, or surface compresses or bends under load and may spring back once when released |
| Reaction | The receiver's torso folds or retreats, knees bend, weight sinks, or the supporting arm adjusts to the load |
| Aftermath | Dust, debris, cloth, or hair settle half a beat late; an imprint or changed contact state carries into the next shot |

## Object and material behavior

Write behavior per material in mechanism sentences, not "realistic gravity". Write wet and dry separately and give each relevant contact its own line; consequences can continue into the next shot.

| Material or contact | Behavior to write |
|---|---|
| Wet fabric and hair | Fabric clings and drags, folds gather at joints; wet hair strands peel apart slowly and tips drag |
| Dry fabric and hair | Fabric flips, billows, settles; hem and hair follow motion, spring back, and settle half a beat later |
| Water | Clings to surfaces, gathers into streams, drips, pools, stains, and leaves a slow wet mark; a skipped object follows a parabola |
| Metal and wood | Bends under pressure, springs back once when released; wood creaks at a joint |
| Sole and ground | Sole grips and presses an imprint; sand or gravel scatters to both sides |
| Hand and object | Palm presses into the object, knuckles whiten, fingers change shape around a handle |
| Body and furniture | Furniture deforms and leans in the direction of force; the imprint stays |
| Upright liquid container | A supported cup stays upright under gravity with its liquid surface level; it tilts only with wrist or collision force and spills only when acceleration or tilt actually causes it |

For a carry, track object weight and inertia through direction changes; for a liquid or particle, keep the surface level, drip, pool, and wet mark consistent with the container's real motion.

## Separate tracks

Write body and object mechanics on one track, performance/gaze/reactions on another (`read_skill performance-direction` when that dimension is in scope), and camera framing/motion on a third (`read_skill cinematography` or `read_skill shot-continuity` when in scope). Do not combine two strong body moves in one time block, and do not use a large camera move to cover a missing support, contact, or occlusion state. Write prompt wording in the project content language; keep dialogue text in its original language.

## Example: cup handover mechanics

Fictional canvas `episode01`. The adopted opening image `keyframe07#image` shows Alice (`alice/winter`, screen left) with her right hand gripping the single upright cup's handle and Bob (screen right) with his left palm already under its base at the cafe table. The shot needs a shared-weight beat before Alice releases.

Time-block plan for `shot07`:

- `0.0–0.8 s`: Bob's left palm presses flat under the cup base and his wrist takes load while his elbow bends; Alice's right fingers stay looped through the handle, her knuckles relaxed. The cup remains vertical over the table, liquid surface level, with no upward pull yet.
- `0.8–2.4 s`: Bob's left forearm lifts slightly and his shoulder carries the weight; Alice's right hand shares support, then her fingers extend and open one by one. The cup stays upright with only a small settle, never jumping between hands.
- `2.4–3.4 s`: Bob's left hand bears full weight; Alice's right hand withdraws screen-right and down to her side, clear of the handle; her coat cuff lags half a beat and settles. Bob's left palm remains the support at the end. Both gazes stay on the cup; the camera stays fixed. Those performance and camera details are separate tracks.
- If the actual adopted `shot07` already shows Alice's hand released by its sampled ending, do not ask the next shot to re-stage both hands supporting; write the next pose from the actual released state, or repair `shot07` only after compute authorization.

## Pitfalls

- Writing abstract action ("she gives him the cup") without force, contact point, weight transfer, or a support foot.
- Releasing the giver's hand before the receiver supports the object, or swapping the holding hand without an action.
- Letting an object move, rotate, spill, or change hands during occlusion without a cause.
- Asking the body to move in two directions at once, or to step/turn without facing and support foot.
- Treating a cup as weightless or tilting it without wrist force; ignoring liquid level, cloth lag, or material response.
- Using "already arrived" states for complex approach motion instead of splitting or reducing the action, or exceeding the shot duration.
- Mixing camera movement or emotional expressions into the mechanics block so the failed contact is hidden.
- Planning from intended text while the actual adopted opening image or previous ending shows a different pose.

## Checks

- [ ] Actual adopted opening image or previous sampled ending was inspected with `view_reference`; the plan starts from its visible pose, contact, and support.
- [ ] Each time block has one main action, states who applies force and who receives it, and fits the shot duration.
- [ ] Contact points, support foot or base of support, reachable path, joint limits, and weight shift are explicit.
- [ ] Handover or transfer shows shared support before release and consistent finger/object contact.
- [ ] Occluded limbs and objects have a stated position and exit pose; nothing vanishes or changes hands silently.
- [ ] Object and material response is concrete (upright cup, liquid level, cloth lag, deformation, aftermath), with no floating or clipping.
- [ ] Camera and performance/gaze/reaction tracks are separate; the ending pose matches the sampled ending or approved repair; any retry is authorized.
