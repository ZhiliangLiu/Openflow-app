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

Use when a shot follows another shot, cut, reverse angle, insert, or continuation: within one multi-shot clip or across clips, between a keyframe and a video, or when a handover pose or object contact must match. This module owns matching adjacent on-screen facts: pose, contact, handover state, camera motion, screen direction, and carried performance or light state. It does not own story-state recovery (conditional: narrative-continuity), detailed motion inference from sampled frames (video-analysis), or multi-segment wiring and identity re-anchoring topology (long-video-chaining).

## Read and inspect before drafting

- Read the relevant script, storyboard, and shot cards, plus previous events, the current and next beats, and the last relevant appearances even if nonadjacent. When shots cross scenes, return to an earlier location, involve a nonadjacent appearance, or depend on flashbacks or approved changes, recover the state with `read_skill narrative-continuity`: persistent versus temporary states, what changed, and any actual-versus-intent conflict.
- Inspect the **actual adopted opening image** for the shot being drafted and the actual adopted previous clip where one exists. Use `view_reference` with 1–8 unbraced addresses; pass `canvas` for local nodes. For example:
  `view_reference({"canvas":"episode01","references":["keyframe07#image","shot07#at=70%","shot07#at=90%"]})`
  It returns ordered labelled images with source address, actual frame index/time, and available video facts; explicit per-item omissions; duplicates refer back. Use percentages before timing is known, then `#t=` or `#f=` when facts give timing. Viewing is read-only and separate from binding media to generation; it creates no cache, protocol, generation, or UI control.
- Never assume `#last` is the ending state. Sample the ending adaptively: coarse percentages, then closer samples around the motion boundary. For deeper movement inference, uncertainty labels, and support-foot analysis, load `read_skill video-analysis` conditionally. Sparse frames do not prove smoothness or continuous contact.
- Reconcile the sampled ending with the script or storyboard before drafting. If actual footage conflicts with intent, the adopted on-screen state is the current basis for the next shot unless the user approves a repair; record the conflict and decision, and never silently write the intended state as if it happened.

## Rules across a cut or handover

- **Define the handover state explicitly.** Record the sampled ending and the planned next opening pose: position, facing, gaze, torso orientation, hands and contact, held objects, action progress, weight-support foot, persistent state changes, known information, camera state, and continuing sound. The next shot starts from the actual sampled ending, not from an assumed intermediate pose.
- **Pose and contact.** Match body orientation, joint and hand pose, finger grip, object support, and contact left/right sides across the cut. Preserve handedness, injuries, and costume details on reverse angles; do not mirror limbs or swap which hand holds an object unless the action shows the change. When cutting on action, carry its direction and approximate velocity so the movement continues on the other side rather than restarting.
- **Handover and transfer.** If a prop is passed between people, the receiving hand contacts and accepts weight before the giver releases; describe shared support, finger position on the handle or base, and object orientation while contact is visible or occluded. If the sampled ending has already completed release, the next pose opens after release rather than re-staging the earlier grip.
- **Camera motion separately.** Match camera position, height, framing and shot size, lens result, viewing axis, and screen direction when the storyboard keeps the same view; when it calls for a hard cut, state the new setup rather than implying a continuous move. Keep one main move axis per shot and match movement direction, start/end framing, and cut type; separate subject movement from camera motion. Preserve the 180-degree line unless a visible move or re-establishing shot explains a crossing.
- **Performance and gaze separately.** Carry the visible expression, gaze target, blink/reaction state, breathing, and hand task from the ending into the start; do not reset a character to a neutral pose after an emotional beat. Keep eyeline direction consistent with the spatial map. For expression and dialogue reaction direction, conditional pointer: `read_skill performance-direction`.
- **Light, geography, and style.** Keep the world light source on the same side of the room and recalculate frame-left/right lit sides for a reverse angle from landmarks; do not copy front-shot screen directions mechanically. Keep landmarks, relative scale, and object counts stable. Carry style through the approved references and style entity, not by rewriting style text per shot.
- **Identity drift.** Anchor the continuation to canonical entity or variant references and compare them with sampled frames. If the previous ending drifts in face, costume, or build, choose a cleaner earlier frame or an image-generation re-anchor bridge as described in long-video-chaining (Topology B); do not propagate a drifted frame by default. Any re-anchor or retry requires explicit compute approval.
- **Clip-level structure.** For multi-shot clips, list every cut at absolute seconds, write the opening state for each shot, and use hard cuts only. The workflow method `segmentationAndAssembly` (`workflow` reference `references/methods/segmentationAndAssembly.md`) owns duration, clip count, cut-point discipline, and constants; do not restate them per shot.

## Example: multi-shot cup handover

Fictional canvas `episode01`; `keyframe07` is the adopted opening still for `shot07`; `shot07` is the previous adopted video. Scene: a cafe table. `alice/winter` is screen left, handing a single upright cup by its handle with her right hand to `bob` screen right, who supports the base with his left hand; they share weight before release. The storyboard planned `shot08` to open with both hands still supporting.

1. **Read the script, storyboard, and current and next beats.** `shot07` covers Alice extending the cup and Bob taking its weight; `shot08` covers Bob accepting it and responding. Earlier appearances establish the single cup, Alice using her right hand, and Bob using his left. The persistent state is one upright cup with its handle toward Alice; temporary state is current grip and contact.
2. **Inspect the actual opening and previous ending.** Call
   `view_reference({"canvas":"episode01","references":["keyframe07#image","shot07#at=70%","shot07#at=90%"]})`.
   Illustrative evidence: `keyframe07#image` shows Alice screen left with her right hand on the handle and Bob screen right with his left palm under the base. `shot07#at=70%` shows both hands supporting the upright cup. `shot07#at=90%` shows Alice's right fingers already clear of the handle while Bob's left palm supports the base. `shot07#last` is motion-blurred with a half-blink, so it is not used as the ending proof. Request closer samples `["shot07#at=84%","shot07#at=88%","shot07#at=92%"]`; the release boundary lies between 88% and 92%. Infer Alice's right hand withdrawing screen-right at a moderate rate; exact speed is uncertain. Alice's left foot bears weight with her right heel slightly lifted in the later samples; earlier support is uncertain because the feet are partly cropped. Bob's left palm supports throughout. Sparse frames do not prove the release is smooth; smoothness is unchecked.
3. **Write the sampled ending and the next pose.** Sampled ending: Bob's left hand is sole support, the cup remains upright, Alice's right hand is withdrawn toward her side, both gazes remain on the cup. Next pose for `shot08` opening: keep Alice screen left and Bob screen right on the same side of the axis; Bob's left hand supports the upright cup at the same height, Alice's right hand stays withdrawn at her side, both still look at the cup. If the planned shared-support opening is required, record the actual-versus-intent conflict and repair `shot07` only after compute authorization; otherwise update `shot08` to open from the actual released state.
4. **Carry each track separately.** Continue the fixed medium two-shot camera, lens, and axis unless the storyboard calls a hard cut; keep the warm window light on the same side of the room; keep Alice's glance and Bob's hand action as separate tracks from camera movement. After `shot08` is generated, inspect its actual opening frames with visual-review before acceptance.

## Pitfalls

- Planning the next shot from script intent while the adopted ending shows a different pose or hand state.
- Chaining `#last` blindly when it is blurred, blinking, or occluded, or sampling too sparsely to locate the motion boundary.
- Writing a next opening pose that resets a hand, prop, or emotional reaction, or mirrors limbs on a reverse angle.
- Crossing the 180-degree line or copying front-shot frame-left light into a reverse angle without recalculating from landmarks.
- Combining camera motion and subject motion into one instruction, or continuing a camera move across a hard cut without stating it.
- Carrying over a drifted face or costume from a tail frame instead of using a clean frame or an approved re-anchor.
- Claiming continuity from sparse frames as if smoothness or continuous contact were proven.
- Re-staging a completed handover in the next shot when the sampled ending already shows release.

## Checks

- [ ] Relevant script, storyboard, current and next beats were read; nonadjacent story states were recovered when needed.
- [ ] Actual adopted opening image and previous ending were inspected with `view_reference`, scoped by `canvas`; frame indices/times, omissions, and uncertainties are recorded.
- [ ] Adaptive coarse samples were followed by closer samples at the motion boundary; `#last` was not assumed.
- [ ] Sampled ending is written out and the next opening pose matches it; pose, gaze, contact, support foot, and object orientation are explicit.
- [ ] Camera motion, performance and gaze, light and geography, and identity are tracked separately and match or change for a stated reason.
- [ ] Sparse samples are not presented as proof of smoothness; actual-versus-intent conflicts are recorded; any repair or retry is authorized; identity uses canonical references or an approved re-anchor.
