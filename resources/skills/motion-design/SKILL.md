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

- Read the current shot's story beat, its planned end state, the next shot's expected opening pose, previous events, and the last relevant appearances even if nonadjacent from the script and storyboard. When shots cross scenes or earlier appearances, recover persistent and temporary states with the `narrative-continuity` skill.
- When an adopted opening image or first frame exists, inspect it with `view_reference` before planning movement. Pass `canvas` for local nodes and 1–8 unbraced addresses; selectors include `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%`. Use percentages before timing is known; returned labels give source address, actual frame index/time, and available video facts, with explicit omissions and duplicates referring back. Reuse labelled images already current in context and request only missing, stale, or ambiguous frames. For example:
  `view_reference({"canvas":"episode01","references":["keyframe07#image"]})`
- Plan from the visible opening pose, hand positions, contact, and object position in that actual image. Name a support foot only when it is visible or clearly inferable; if the frame crops the feet, record support foot as uncertain rather than asserting one. Do not replace the visible state with the intended text description. If no image exists, label the starting pose as planned. If the opening conflicts with the script, record the conflict and follow narrative-continuity rather than silently correcting one version.
- When continuing a previous adopted clip, start from its actual last clearly inspected sampled ending (see the `shot-continuity` and `video-analysis` skills), not from an assumed mid-action pose or an assumed true final frame. Viewing is read-only and separate from binding media to generation. Any generation or retry requires explicit compute approval.
- If a handover frame is taken earlier than the outgoing clip's final frame, either trim the outgoing clip at that handover point or state the intentional overlap so the next shot does not jump backward in time. Record which option applies.
- Plan in time blocks, one action per block, and keep the total motion within the shot duration. State speed changes explicitly (real time throughout, or slowed only at a named impact). Leave room for editing margins as required by the workflow method `segmentationAndAssembly` (`workflow` reference `references/methods/segmentationAndAssembly.md`).

## Physically feasible movement

- **Force and contact.** Every displacement states who applies force, who receives it, and the reaction. Name at least one geometric contact point: where a hand grips the handle, where a palm supports a base, where a foot lands, where an object rests on a surface. No object moves without force, support changes, or an explicit release.
- **Support and balance.** Name the support foot or base of support when a body moves or shifts weight and it is visible or planable. Keep the center of mass plausible over the feet, respect reachable arm and leg paths and joint limits, and do not ask a body to slide, clip, or turn through a surface. Write direction and facing before, during, and after movement; "steps back" alone often turns the body first, so add facing and a body lock when needed.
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
| Deformation | Only where the actual body, object, or surface compresses, flexes, or bends under that load; a rigid object or solid surface stays rigid and shows reaction through sound, vibration, or recoil instead |
| Reaction | The receiver's torso folds or retreats, knees bend, weight sinks, or the supporting arm adjusts to the load; scale the reaction to the force rather than assuming one fixed distance |
| Aftermath | Dust, debris, cloth, or hair settle half a beat late; an imprint or changed contact state carries into the next shot |

## Object and material behavior

Write behavior per material in mechanism sentences, not "realistic gravity". Write wet and dry separately and give each relevant contact its own line; consequences can continue into the next shot. Cover only materials and contacts that actually appear, and condition the behavior on the material's rigidity, thickness, load, and the genre.

| Material or contact | Behavior to write |
|---|---|
| Wet fabric and hair | Fabric clings and drags, folds gather at joints; wet hair strands peel apart slowly and tips drag |
| Dry fabric and hair | Fabric flips, billows, settles; hem and hair follow motion, spring back, and settle half a beat later |
| Water | Clings to surfaces, gathers into streams, drips, pools, stains, and leaves a slow wet mark; a skipped object follows a parabola |
| Metal | A heavy or thick metal pot stays rigid; thin sheet, wire, or light metal may deflect under pressure and spring back once when released |
| Wood | Heavy solid wood barely moves; a light joint, thin board, or chair seat may flex slightly and creak under load and settle when released |
| Sole and ground | Sole grips and presses an imprint; sand or gravel scatters to both sides |
| Hand and object | Palm presses into the object, knuckles whiten, fingers change shape around a handle |
| Body and furniture | Upholstery or light furniture compresses or shifts under load; a heavy solid table stays rigid, and friction may drag a light piece slightly and leave marks |
| Upright liquid container | A supported cup stays upright under gravity with its liquid surface level; it tilts only with wrist or collision force and spills only when acceleration or tilt actually causes it |

For a carry, track object weight and inertia through direction changes; for a liquid, keep the surface level, drip, pool, and wet mark consistent with the container's real motion; for smoke, dust, or spray particles, drift downwind in foreground, middle, and background layers.

## Genre and scale conditions

- **Impact feel** (a brief flash or freeze, screen shake, attacking-limb compression, receiver fold) belongs to action, fight, or stylized shots where the genre supports it; omit it in quiet realistic scenes. Keep the burst brief and tied to contact rather than a fixed frame count.
- **Aerial layering** (air occupying much of the frame in three value layers: thin high clouds darkest, mid-level mist in the middle, bright horizon band brightest; water reflections repeat the layers) belongs only to large exteriors and establishing shots.
- **Animals and crowds:** do not invent detailed animal gaits or individual crowd choreography; approximate them with causality, weight, and contact.

## Separate tracks

Write body and object mechanics on one track, performance/gaze/reactions on another (the `performance-direction` skill when that dimension is in scope), and camera framing/motion on a third (the `cinematography` or `shot-continuity` skill when in scope). Do not combine two strong body moves in one time block, and do not use a large camera move to cover a missing support, contact, or occlusion state. Avoid making body action and camera movement intense at the same moment. Write prompt wording in the project content language; keep dialogue text in its original language.

## Example: cup handover mechanics

Fictional canvas `episode01`. The adopted opening image `keyframe07#image` shows a fixed medium two-shot with Alice (`alice/winter`, screen left) and Bob (screen right) at a cafe table with their hands on a single upright cup: Alice's right hand grips the cup handle and Bob's left palm is already flat under its base in shared contact, both gaze at the cup, and overcast daylight falls from frame left. The feet are outside the cropped medium frame, so the support foot is unknown and must not be asserted. The shot needs a shared-weight beat before Alice releases.

Illustrative time-block plan for a 4 s `shot07` (scale the blocks in proportion to the real clip duration):

- `0.0–1.2 s` (0–30%): Bob's left palm presses flat under the cup base and his wrist takes load while his elbow bends; Alice's right fingers stay looped through the handle, her knuckles relaxed. The cup remains vertical over the table, liquid surface level, with no upward pull yet.
- `1.2–2.8 s` (30–70%): Bob's left forearm lifts slightly and his shoulder carries its share of the weight; Alice's right hand keeps sharing support through the 70% sample, with both hands holding the upright cup. The cup stays upright with only a small settle, never jumping between hands.
- `2.8–3.6 s` (70–90%): Bob's left hand takes full weight as Alice's fingers extend and open one by one around the 88–92% release boundary; by 90% her fingers are clear of the handle and Bob's left palm alone supports the upright cup.
- `3.6–3.84 s` (90–96%): Alice's right hand withdraws back toward herself on screen left and down to her side; her coat cuff lags half a beat and settles. Bob's left palm remains the support. Both gazes stay on the cup; the camera stays fixed. Those performance and camera details are separate tracks.
- `3.84–4.0 s` (96–100%): hold the released state: Bob's left hand supports the upright cup, Alice's right hand rests at her side, both still look at the cup.

Actual-versus-intended check: the 70% and 88–92% samples are actual footage at their returned frame times, and this 4 s plan places shared support at 70%, the release boundary between 88% and 92%, and withdrawal just after. If the real clip duration differs, rescale the planned proportions and compare returned frame times, not assumed seconds. If the actual adopted `shot07` shows fingers still on the handle at 90–92% or shows a different release timing or pose, record the actual-versus-intended conflict and write the next pose from the actual released state, or repair `shot07` only after compute authorization. The last clearly inspected sample is the sampled ending, not proof of the true final frame; if `#last` is blurred or omitted, note that the exact final state is unverified rather than equating the sampled ending with the true end.

## Pitfalls

- Writing abstract action ("she gives him the cup") without force, contact point, weight transfer, or a support foot when it is visible.
- Releasing the giver's hand before the receiver supports the object, or swapping the holding hand without an action.
- Letting an object move, rotate, spill, or change hands during occlusion without a cause.
- Asking the body to move in two directions at once, or to step/turn without facing and a support foot.
- Treating a cup as weightless or tilting it without wrist force; ignoring liquid level, cloth lag, or material response.
- Claiming every metal bends, every wood joint springs, or every piece of furniture deforms regardless of material, thickness, load, and genre.
- Claiming a support foot that is cropped out of frame, or asserting a plan time block as observed footage when sampled frames disagree.
- Using "already arrived" states for complex approach motion instead of splitting or reducing the action, or exceeding the shot duration.
- Mixing camera movement or emotional expressions into the mechanics block so the failed contact is hidden.
- Planning from intended text while the actual adopted opening image or previous ending shows a different pose.
- Choosing an earlier handover frame than the outgoing clip end without trimming the outgoing clip or stating the intentional overlap.

## Checks

- [ ] Actual adopted opening image or previous sampled ending was inspected with `view_reference` (reusing current labelled images and requesting only missing, stale, or ambiguous frames); the plan starts from its visible pose, contact, and support, with cropped support foot marked uncertain.
- [ ] Each time block has one main action, states who applies force and who receives it, and fits the shot duration.
- [ ] Contact points, support foot or base of support when visible or planable, reachable path, joint limits, and weight shift are explicit.
- [ ] Handover or transfer shows shared support before release and consistent finger/object contact.
- [ ] Occluded limbs and objects have a stated position and exit pose; nothing vanishes or changes hands silently.
- [ ] Object and material response is concrete and conditional on the actual material, force, and genre (upright cup, liquid level, cloth lag, deformation only where it bends), with no floating or clipping.
- [ ] Camera and performance/gaze/reaction tracks are separate; the ending pose matches the actual sampled ending or approved repair; an earlier handover frame matches the outgoing clip or states its overlap; any retry is authorized.
