---
name: video-analysis
description: 'Inspect selected frames from previous clips to infer movement and handover state.'
metadata:
  version: "1.0.0"
  displayName: Video analysis
  author: Openflow
---

# Video Analysis

## Scope

Inspect selected frames from previous adopted clips and adopted stills to infer actual movement, pose, support, and handover state before drafting a continuation or next shot. This module owns read-only frame sampling and movement inference. Visual review of a newly generated result uses the same inspection interface, and story-state reconciliation belongs to narrative-continuity.

## Shared interface: `view_reference`

```text
view_reference({"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]})
```

- Pass 1–8 unbraced semantic addresses in `references`; do not wrap them in `@{...}`. Split larger requests into batches of at most 8.
- `canvas` is required for local nodes such as `shot07` or `keyframe07`. Entity, variant, and direct media addresses such as `alice/winter#image` or `media:imports/...` are also accepted.
- Supported selectors include `#first`, `#last`, `#f=0` (zero-based frame index), `#t=2.5s`, and `#at=50%`. They work on adopted outputs, entities and variants, and media paths.
- Use percentages before timing is known. Once the returned video facts give the actual frame index or time, use `#t=` or `#f=`, or closer `#at=` samples, for precision.
- The result returns ordered, labelled images in request order, each with its source address and actual frame index/time plus available video facts. Omitted items are reported explicitly; handle an omission as not inspected. Duplicate addresses refer back to their earlier item rather than producing a new image.
- Viewing is read-only and separate from binding media to generation. Looking at a frame does not add an input slot or reference to a node, does not generate, and does not authorize a retry. When generation is separately authorized, choose and bind input roles deliberately with the protocol or reference-binding guidance.
- There is no persistent cache, new protocol, generation action, or UI control behind this call. Keep all compute approval gates intact.
- Never claim visual inspection from text, metadata, a filename, a file path, or an earlier summary. If `view_reference` is unavailable, fails, or omits an item, say what could not be inspected.

## Adaptive sampling procedure

1. **Scope first.** Read the relevant script, storyboard, previous events, current and next beats, and the last relevant appearances even if nonadjacent before inferring movement. Confirm which previous adopted clip or opening still applies and pass its `canvas` when it is a local node. Inspect the actual adopted output or opening image, not only the intended prompt.
2. **Start coarse with adaptive percentages.** Choose a few samples where the action likely changes, for example `["shot07#at=10%","shot07#at=50%","shot07#at=90%"]`. Do not begin with a blind dense grid, and do not assume `#last` is the ending state.
3. **Find the motion boundary.** Compare the labelled frames for a change in pose, hand contact, direction, or object support. Request closer samples around that boundary, for example moving from `#at=70%`, `#at=90%` to `#at=84%`, `#at=88%`, `#at=92%`. Once timing is known, `#t=` or `#f=` can target the boundary directly.
4. **Treat `#last` as one candidate.** Final frames are often motion-blurred, half-blinking, heavily occluded, or already past the beat. Read the returned actual index/time, inspect preceding crisp frames, and note when `#last` is blurred, omitted, or shows a different pose than expected.
5. **Track identity.** Include a canonical entity or variant image such as `alice/winter#image` in the call or compare it in a paired call. Check face shape, hairline, build, wardrobe, and identifying anchors. If sampled frames drift from the canonical reference, do not treat the drifted frame as a reliable handover; choose a cleaner earlier frame or plan a re-anchor bridge only after following long-video-chaining and obtaining compute approval.

## Infer movement and handover state

For each inference, distinguish **observed** (clear sampled frame evidence with address and frame index/time), **inferred** (movement supported by consecutive frames), **uncertain** (blur, occlusion, crop, or too few samples), and **unchecked** (not inspected).

- **Direction:** name the subject's and object's screen or world direction between consecutive labelled frames. Separate camera motion from subject motion using fixed landmarks; do not attribute a camera move to the actor.
- **Velocity and acceleration:** describe approximate rate only from clear distinct samples and their actual frame times or indices. State uncertainty. Sparse frames do not prove smoothness, constant speed, continuous contact, lip sync, audio, or the absence of flicker and hand artifacts; mark temporal smoothness unchecked unless reviewed in playback or with dense validated sampling.
- **Pose:** report torso facing, head and gaze direction, arm and hand positions, grip, object orientation, and contact. Use closer samples at a contact or release boundary.
- **Support foot and weight:** identify which foot is planted, heel-flat-toe-off phase, and the weight-shift direction when visible. If the feet are cropped, occluded, or blurred, write "support foot uncertain" rather than inventing one; carry that uncertainty into the next pose.
- **Handover state:** record ending position and facing, hands and contact, held objects and count, prop state, action progress, gaze and visible performance, camera/framing/axis/light state at the cut, direction and velocity at the cut, support foot, and any persistent state from earlier scenes. Check these against the script, storyboard, and current and next beats. When actual footage conflicts with intent, record the conflict and follow the narrative-continuity rule: match the actual on-screen state or flag an authorized repair.

## Example: multi-shot cup handover

Fictional canvas `episode01`. `keyframe07` is the adopted opening still for `shot07`, and `shot07` is the previous adopted clip. In the cafe scene, Alice (`alice/winter`, screen left) hands a single upright cup by its handle with her right hand to Bob (screen right), who supports the base with his left hand; they share weight before release.

1. Request canonical identity and coarse samples:
   `view_reference({"canvas":"episode01","references":["alice/winter#image","shot07#at=70%","shot07#at=90%"]})`
2. Illustrative returned evidence: `alice/winter#image` is the canonical still. `shot07#at=70%` shows both hands supporting the upright cup. `shot07#at=90%` shows Alice's right fingers already clear of the handle while Bob's left palm supports the base. `shot07#last` is motion-blurred with a half-blink, so it is not used as the handover proof.
3. Request closer samples at the motion boundary: `["shot07#at=84%","shot07#at=88%","shot07#at=92%"]`. The release boundary falls between the 88% and 92% samples. Infer Alice's right hand withdrawing screen-right at a moderate rate from the three clear frames; exact speed is uncertain. Alice's left foot bears weight with her right heel slightly lifted in the 90–92% frames, while earlier weight is uncertain because the feet are partly cropped. Bob's left palm supports the base throughout. Sparse samples do not prove the release is smooth throughout; smoothness is unchecked unless playback or validated dense sampling confirms it.
4. Record the **sampled ending**: Bob's left hand is the sole support, the cup stays upright, Alice's right hand is withdrawn toward her side, and both gazes remain on the cup. Plan the **next pose** for `shot08`: open on Bob's left hand supporting the upright cup with Alice's right hand withdrawn at her side, both still looking at the cup, and keep the same screen sides and axis. If the storyboard intended both hands to still support at the opening of `shot08`, record the actual-versus-intent conflict and repair `shot07` only after compute authorization.

## Prevent identity drift

- Anchor continuation decisions to canonical entity or variant images, and inspect those frames next to the sampled ending. Do not copy an ending frame forward only because it is `#last`.
- If the face or costume drifts in the tail, choose a crisp earlier handover frame within the same action or build an image-generation re-anchor bridge as described in long-video-chaining (Topology B). That generation and any retry require explicit compute approval.
- Keep the observed facts, inferences, and uncertainties together with the selected handover address. When generation is authorized, wire the chosen frame or reference separately; viewing never binds it.

## Pitfalls

- Calling `view_reference` without `canvas` for local nodes, or wrapping addresses in `@{...}`.
- Sending more than 8 references in one call instead of batching, or ignoring an explicitly omitted item.
- Starting with a dense blind sample set, or trusting `#last` when it is blurred, blinking, or occluded.
- Treating percentage samples as exact times without using the returned frame index/time, or using `#t=` before timing is known.
- Reporting direction, velocity, pose, or support foot as fact when the frames are sparse, cropped, or ambiguous.
- Claiming smooth motion, continuous contact, lip sync, or audio from sparse frames.
- Assuming viewing a frame binds it to a generation request or authorizes a retry.
- Starting a continuation from a drifted identity instead of a canonical reference or approved re-anchor.

## Checks

- [ ] `canvas` is set for local nodes; 1–8 unbraced addresses per call; percentages precede known timing; omissions and duplicates are handled.
- [ ] Actual adopted output and opening still were inspected; labels, frame indices/times, and video facts are recorded.
- [ ] Coarse adaptive percentages were followed by closer samples at the motion boundary; `#last` was not chosen blindly.
- [ ] Direction, velocity, pose, support foot, and handover state are reported with observed/inferred/uncertain/unchecked labels.
- [ ] Sparse frames are not presented as proof of smoothness, sync, or audio.
- [ ] Canonical identity was compared; drift triggers a clean frame or approved re-anchor, never silent propagation.
- [ ] Sampled ending and next pose are explicit; conflicts with story intent are recorded; viewing remains separate from media binding and compute authorization.
