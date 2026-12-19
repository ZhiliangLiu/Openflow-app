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

Plan natural, physically feasible movement inside a shot and across a handover: weight shifts, support and balance, hand and object contact, transfer of weight or possession, occlusion states, timing, and material response. Owns body and object mechanics; camera motion belongs to `cinematography`/`shot-continuity`, expressions and dialogue reactions to `performance-direction`, narrative state to `narrative-continuity`, and prompt syntax to `video-prompting`.

## Anchor to the actual opening state

- Read the current shot's beat, planned end state, next shot's expected opening pose, previous events, and last relevant appearances even if nonadjacent; when shots cross scenes or earlier appearances, recover persistent and temporary states with `narrative-continuity`.
- When an adopted opening image or first frame exists, inspect it with `view_reference` before planning movement (address rules in `video-analysis`), reusing current labelled images. Plan from the visible opening pose, hand positions, contact and object position; name a support foot only when visible or clearly inferable, and record it as uncertain when the feet are cropped. If no image exists, label the starting pose planned; if the opening conflicts with script, record the conflict and follow `narrative-continuity`.
- When continuing a previous adopted clip, start from its actual last clearly inspected sampled ending (`shot-continuity`, `video-analysis`), not an assumed mid-action pose or true final frame. Viewing is read-only and separate from binding media; any generation or retry needs explicit compute approval. If a handover frame is earlier than the outgoing clip's final frame, trim there or state the intentional overlap so the next shot does not jump backward.
- Plan in time blocks, one main action per block, keeping total motion within the shot duration. State speed changes explicitly (real time throughout, or slowed only at a named impact); leave editing margins as required by `segmentationAndAssembly` (`workflow` reference `references/methods/segmentationAndAssembly.md`).

## Physically feasible movement

- **Force and contact.** Every displacement states who applies force, who receives it, and the reaction; name at least one geometric contact point (hand on handle, palm under base, foot landing, object resting on surface). No object moves without force, support change or explicit release.
- **Support and balance.** Name the support foot or base of support when a body moves or shifts weight and it is visible or planable; keep center of mass plausible over the feet, respect reachable arm/leg paths and joint limits, and do not slide, clip or turn a body through a surface. Write direction and facing before, during and after movement ("steps back" often turns the body first, so add facing and a body lock when needed).
- **Contact and transfer.** For a handover or shared carry, the receiver's contact lands and accepts weight before the giver releases; write shared support, finger position on handle/base, wrist/elbow load and object orientation during transfer. Never release both hands at once, jump an object between hands, or pass a grip through a handle.
- **Contact and impact stages.** For a handover, collision, carry or fight, write the stages that apply in order: before-contact wind-up, exact contact point, deformation only where the body or object actually compresses or bends (a rigid object reacts through sound, vibration or recoil), reaction scaled to the force rather than a fixed distance, and aftermath (cloth, hair, dust or debris settle half a beat late and the changed state carries into the next shot).
- **Occluded states.** When a hand, limb or object passes behind a body, frame edge, cloth or prop, state where it is, what it supports or holds, and its pose at occlusion exit; an occluded object cannot vanish, change hands or reappear in a new orientation without an event.
- **Locomotion chains.** Write the mechanism chain where it matters; if a complex approach is not needed, write the reached state instead ("already mid-draw: the gun has left the holster, the muzzle is rising"). Cloth and hair lag half a beat behind the body and settle.
- **Materials.** Write behavior per material in mechanism sentences, not "realistic gravity"; cover only materials and contacts that appear, condition on rigidity, thickness, load and genre, and write wet and dry separately. A supported cup stays upright with its liquid surface level, tilts only with wrist/collision force and spills only when acceleration/tilt actually causes it; track weight/inertia, keep liquid level/drip/pool/wet mark consistent, and let smoke/dust/spray drift downwind across depth layers. Wet cloth clings and drags; thin/light objects may flex and settle while thick/heavy ones stay rigid; soles grip or scatter ground according to surface.
- **Genre and scale.** Impact feel (brief flash/freeze, screen shake, attacking-limb compression, receiver fold) belongs only to action, fight or stylized shots where the genre supports it and stays tied to contact rather than a fixed frame count. Aerial layering belongs only to large exteriors/establishing shots. For animals and crowds, do not invent detailed gait/choreography; approximate with causality, weight and contact.

## Separate tracks

Write body/object mechanics on one track, performance/gaze/reactions on another (`performance-direction`), and camera framing/motion on a third (`cinematography` or `shot-continuity`). Do not combine two strong body moves in one time block, do not use a large camera move to cover missing support/contact/occlusion, and avoid intense body action and camera movement at the same moment. Write prompt wording in the project content language; keep dialogue text in its original language.

## Pitfalls

Abstract action without force, contact point, weight transfer or a visible support foot; releasing the giver before the receiver supports; swapping hands without action; moving/rotating/spilling/changing hands during occlusion without cause; moving two directions at once or stepping/turning without facing/support; treating a cup as weightless or tilting it without wrist force; ignoring liquid level, cloth lag or material response; claiming all metal/wood/furniture bends regardless of thickness/load/genre; claiming a cropped support foot or presenting a planned time block as observed footage that disagrees with samples; using "already arrived" instead of complex approach or exceeding duration; mixing camera movement/expressions into mechanics so a failed contact is hidden; planning from intended text instead of the actual opening; earlier handover frame without trim/overlap.
