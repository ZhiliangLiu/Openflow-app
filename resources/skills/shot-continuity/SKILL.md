---
name: shot-continuity
description: 'Match adjacent shots, camera motion, pose and handover state.'
metadata:
  version: "1.0.0"
  displayName: Shot continuity
  author: Openflow
---

# Shot Continuity

## Scope

Use when a shot follows another shot, cut, reverse angle, insert, or continuation: within one multi-shot clip or across clips, between a keyframe and a video, or when a handover pose or object contact must match. This module owns matching adjacent on-screen facts: pose, contact, handover state, camera motion, screen direction, and carried performance or light state. It does not own story-state recovery (conditional: the `narrative-continuity` skill), detailed motion inference from sampled frames (`video-analysis`), or multi-segment wiring and identity re-anchoring topology (`long-video-chaining`).

## Read and inspect before drafting

- Read the relevant script, storyboard, and shot cards, plus previous events, the current and next beats, and the last relevant appearances even if nonadjacent. When shots cross scenes, return to an earlier location, involve a nonadjacent appearance, or depend on flashbacks or approved changes, recover the state with the `narrative-continuity` skill: persistent versus temporary states, what changed, and any actual-versus-intent conflict.
- Inspect the **actual adopted opening image** for the shot being drafted and the actual adopted previous clip where one exists. Use `view_reference` with 1–8 unbraced addresses and `canvas` for local nodes; reuse labelled images already current in context and request only missing, stale, or ambiguous frames. For example:
  `view_reference({"canvas":"episode01","references":["keyframe07#image","shot07#at=70%","shot07#at=90%","shot07#last"]})`
  It returns ordered labelled images with source address, actual frame index/time, and available video facts; explicit per-item omissions; duplicates refer back. Use percentages before timing is known, then `#t=` or `#f=` when facts give timing. Viewing is read-only and separate from binding media to generation.
- Never assume `#last` is the ending state, and do not claim it is blurred or omitted without requesting it. Sample the ending adaptively: coarse percentages, then closer samples around the motion boundary. For deeper movement inference, uncertainty labels, and support-foot analysis, use the `video-analysis` skill when that dimension is in scope. Sparse frames do not prove smoothness or continuous contact. The sampled ending is the last clearly inspected sampled state, not proof of the true final frame; note uncertainty when the tail is blurred, omitted, or unverified.
- Reconcile the sampled ending with the script or storyboard before drafting. Distinguish an ordinary realized variation (a different but valid pose, timing, or contact) from a clear generation error such as drifted or swapped identity, an extra or missing prop, or a wrong plot event. Match a valid actual state in the next shot unless the user approves a repair; record the conflict and decision, and never silently write the intended state as if it happened. Do not auto-adopt an obvious identity drift or plot mistake as canon; flag it and choose a cleaner handover frame or approved repair.

## Rules across a cut or handover

- **Define the handover state explicitly.** Record the sampled ending and the planned next opening pose: position, facing, gaze, torso orientation, hands and contact, held objects, action progress, weight-support foot when visible or marked uncertain, persistent state changes, known information, camera state, and continuing sound. The next shot starts from the actual sampled ending, not from an assumed intermediate pose or an assumed true final frame.
- **Earlier handover frame.** If a clean handover frame is taken earlier than the outgoing clip's final frame, either trim the outgoing clip at that handover point or state the intentional overlap and match the same action time; otherwise the next shot rewinds or jumps backward. Record which choice applies.
- **Pose and contact.** Match body orientation, joint and hand pose, finger grip, object support, and contact left/right sides across the cut. Preserve handedness, injuries, and costume details on reverse angles; do not mirror limbs or swap which hand holds an object unless the action shows the change. When cutting on action, carry its direction and approximate velocity so the movement continues on the other side rather than restarting.
- **Handover and transfer.** If a prop is passed between people, the receiving hand contacts and accepts weight before the giver releases; describe shared support, finger position on the handle or base, and object orientation while contact is visible or occluded. If the sampled ending has already completed release, the next pose opens after release rather than re-staging the earlier grip.
- **Camera motion separately.** Match camera position, height, framing and shot size, lens result, viewing axis, and screen direction when the storyboard keeps the same view; when it calls for a hard cut, state the new setup rather than implying a continuous move. Keep one main move axis per shot and match movement direction, start/end framing, and cut type; separate subject movement from camera motion. Preserve the 180-degree line unless a visible move or re-establishing shot explains a crossing.
- **Performance and gaze separately.** Carry the visible expression, gaze target, blink/reaction state, breathing, and hand task from the ending into the start; do not reset a character to a neutral pose after an emotional beat. Keep eyeline direction consistent with the spatial map. For expression and dialogue reaction direction, use the `performance-direction` skill when that dimension is in scope.
- **Light, geography, and style.** Keep the world light source on the same side of the room and recalculate frame-left/right lit sides for a reverse angle from landmarks; do not copy front-shot screen directions mechanically. Keep landmarks, relative scale, and object counts stable. Carry style through the approved references and style entity, not by rewriting style text per shot.
- **Identity drift.** Anchor the continuation to canonical entity or variant references and compare them with sampled frames. If the previous ending drifts in face, costume, or build, choose a cleaner earlier frame or an image-generation re-anchor bridge as described in long-video-chaining (Topology B); do not propagate a drifted frame by default. Any re-anchor or retry requires explicit compute approval.
- **Clip-level structure.** For multi-shot clips, list every cut at absolute seconds, write the opening state for each shot, and use hard cuts only. The workflow method `segmentationAndAssembly` (`workflow` reference `references/methods/segmentationAndAssembly.md`) owns duration, clip count, cut-point discipline, and constants; do not restate them per shot.

## Example: multi-shot cup handover

Fictional canvas `episode01`; `keyframe07` is the adopted opening still for `shot07`; `shot07` is the previous adopted video. Scene: a cafe table, fixed medium two-shot with Alice (`alice/winter`, screen left) handing a single upright cup by its handle with her right hand to `bob` (screen right), who supports the base with his left palm. The opening frame is shared contact with both hands by the cafe table, both gaze at the cup, and overcast daylight from frame left. They share weight before release. The medium framing crops the feet, so support foot is not readable. The storyboard planned `shot08` to open with both hands still supporting.

1. **Read the script, storyboard, and current and next beats.** `shot07` covers Alice extending the cup and Bob taking its weight; `shot08` covers Bob accepting it and responding. Earlier appearances establish the single cup, Alice using her right hand, and Bob using his left palm. The persistent state is one upright cup with its handle toward Alice; temporary state is current grip and contact.
2. **Inspect the actual opening and previous ending.** Call
   `view_reference({"canvas":"episode01","references":["keyframe07#image","shot07#at=70%","shot07#at=90%","shot07#last"]})`.
   Illustrative evidence: `keyframe07#image` shows Alice screen left with her right hand on the handle and Bob screen right with his left palm under the base in shared contact; both gaze at the cup under overcast light from frame left. `shot07#at=70%` shows both hands supporting the upright cup. `shot07#at=90%` shows Alice's right fingers already clear of the handle while Bob's left palm supports the base. `shot07#last` was requested and returned motion-blurred with a half-blink, so it is not used as the ending proof and the exact final frame remains unverified. Request closer samples `["shot07#at=84%","shot07#at=88%","shot07#at=92%"]`; the release boundary lies between 88% and 92%. Infer Alice's right hand withdrawing back toward herself on screen left at a moderate rate; exact speed is uncertain. Support foot is uncertain because the feet are cropped in the medium two-shot. Bob's left palm supports throughout. Sparse frames do not prove the release is smooth; smoothness is unchecked. The sampled ending is the last clearly inspected state (around 92%), not proof of the true end.
3. **Write the sampled ending and the next pose.** Sampled ending: Bob screen right's left hand is sole support, the cup remains upright, Alice screen left's right hand is withdrawn back toward herself at her side, both gazes remain on the cup, and the fixed medium two-shot with overcast light from frame left continues. Next pose for `shot08` opening: keep Alice screen left and Bob screen right on the same side of the axis; Bob screen right's left palm supports the upright cup on the cafe table, Alice screen left's right hand stays withdrawn at her side, both still look at the cup, and the same fixed medium framing and overcast frame-left light continue. If the planned shared-support opening is required, record the actual-versus-intent conflict and repair `shot07` only after compute authorization; otherwise update `shot08` to open from the actual released state. If using an earlier frame than the outgoing clip's end as the handover, trim `shot07` at that handover or state the intentional overlap so `shot08` does not jump backward.
4. **Carry each track separately.** Continue the fixed medium two-shot camera, lens, and axis unless the storyboard calls a hard cut; keep the overcast light from frame left on the same side of the room; keep Alice's glance and Bob's hand action as separate tracks from camera movement. After `shot08` is generated, inspect its actual opening frames with the `visual-review` skill before acceptance.

## Pitfalls

- Planning the next shot from script intent while the adopted ending shows a different pose or hand state, or auto-adopting an identity drift or plot mistake as canon.
- Chaining `#last` blindly when it is blurred, blinking, or occluded, or sampling too sparsely to locate the motion boundary; claiming `#last` is blurred without requesting it.
- Equating the sampled ending with the true end, or claiming a support foot that is cropped out of frame.
- Choosing an earlier handover frame than the outgoing clip end without trimming the outgoing clip or stating the intentional overlap, causing a temporal jump.
- Writing a next opening pose that resets a hand, prop, or emotional reaction, or mirrors limbs on a reverse angle.
- Crossing the 180-degree line or copying front-shot frame-left light into a reverse angle without recalculating from landmarks.
- Combining camera motion and subject motion into one instruction, or continuing a camera move across a hard cut without stating it.
- Carrying over a drifted face or costume from a tail frame instead of using a clean frame or an approved re-anchor.
- Claiming continuity from sparse frames as if smoothness or continuous contact were proven.
- Re-staging a completed handover in the next shot when the sampled ending already shows release.

## Checks

- [ ] Relevant script, storyboard, current and next beats were read; nonadjacent story states were recovered when needed.
- [ ] Actual adopted opening image and previous ending were inspected with `view_reference`, scoped by `canvas` and reusing current labelled images where valid; frame indices/times, omissions, and uncertainties are recorded.
- [ ] Adaptive coarse samples were followed by closer samples at the motion boundary; `#last` was requested before any blur claim and was not assumed as the ending.
- [ ] Sampled ending is written out as the last inspected state (not assumed true end) and the next opening pose matches it; pose, gaze, contact, support foot when visible or marked uncertain, and object orientation are explicit.
- [ ] Any earlier handover frame matches the outgoing clip through a trim or stated intentional overlap, with no temporal jump.
- [ ] Camera motion, performance and gaze, light and geography, and identity are tracked separately and match or change for a stated reason.
- [ ] Sparse samples are not presented as proof of smoothness; actual-versus-intent conflicts and identity/plot mistakes are recorded rather than silently adopted; any repair or retry is authorized; identity uses canonical references or an approved re-anchor.
