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
- Reuse labelled images already returned in the current context when they are still current; request only missing, stale, or ambiguous frames instead of re-viewing everything.
- Viewing is read-only and separate from binding media to generation. Looking at a frame does not add an input slot or reference to a node, does not generate, and does not authorize a retry. When generation is separately authorized, choose and bind input roles deliberately with the protocol or reference-binding guidance. Keep all compute approval gates intact.
- Never claim visual inspection from text, metadata, a filename, a file path, or an earlier summary. If `view_reference` is unavailable, fails, or omits an item, say what could not be inspected.

## Adaptive sampling procedure

1. **Scope first.** Read the relevant script, storyboard, previous events, current and next beats, and the last relevant appearances even if nonadjacent before inferring movement. Confirm which previous adopted clip or opening still applies and pass its `canvas` when it is a local node. Inspect the actual adopted output or opening image, not only the intended prompt.
2. **Start coarse with adaptive percentages.** Choose a few samples where the action likely changes, for example `["shot07#at=10%","shot07#at=50%","shot07#at=90%"]`. Do not begin with a blind dense grid, and do not assume `#last` is the ending state.
3. **Find the motion boundary.** Compare the labelled frames for a change in pose, hand contact, direction, or object support. Request closer samples around that boundary, for example moving from `#at=70%`, `#at=90%` to `#at=84%`, `#at=88%`, `#at=92%`. Once timing is known, `#t=` or `#f=` can target the boundary directly.
4. **Treat `#last` as one candidate.** Request `#last` when you need to evaluate the final frame; do not claim it is blurred, omitted, or different without having requested it. Final frames are often motion-blurred, half-blinking, heavily occluded, or already past the beat. Read the returned actual index/time, inspect preceding crisp frames, and note when `#last` is blurred, omitted, or shows a different pose than expected.
5. **Track identity.** Include a canonical entity or variant image such as `alice/winter#image` in the call or compare it in a paired call. Check face shape, hairline, build, wardrobe, and identifying anchors. If sampled frames drift from the canonical reference, do not treat the drifted frame as a reliable handover; choose a cleaner earlier frame or plan a re-anchor bridge only after following long-video-chaining and obtaining compute approval. Do not auto-adopt an identity drift or clear plot mistake as canon.

## Infer movement and handover state

For each inference, distinguish **observed** (clear sampled frame evidence with address and frame index/time), **inferred** (movement supported by consecutive frames), **uncertain** (blur, occlusion, crop, or too few samples), and **unchecked** (not inspected). The sampled ending is the last clearly inspected sampled state, not proof of the true final frame.

- **Direction:** name the subject's and object's screen or world direction between consecutive labelled frames. Separate camera motion from subject motion using fixed landmarks; do not attribute a camera move to the actor.
- **Velocity and acceleration:** describe approximate rate only from clear distinct samples and their actual frame times or indices. State uncertainty. Sparse frames do not prove smoothness, constant speed, continuous contact, lip sync, audio, or the absence of flicker and hand artifacts; mark temporal smoothness unchecked unless reviewed in playback or with dense validated sampling.
- **Pose:** report torso facing, head and gaze direction, arm and hand positions, grip, object orientation, and contact. Use closer samples at a contact or release boundary.
- **Support foot and weight:** identify which foot is planted, heel-flat-toe-off phase, and the weight-shift direction when visible. If the feet are cropped, occluded, or blurred, write "support foot uncertain" rather than inventing one; carry that uncertainty into the next pose.
- **Handover state:** record ending position and facing, hands and contact, held objects and count, prop state, action progress, gaze and visible performance, camera/framing/axis/light state at the cut, direction and velocity at the cut, support foot when visible or marked uncertain, and any persistent state from earlier scenes. Check these against the script, storyboard, and current and next beats.
- **Actual versus intent:** distinguish an ordinary realized variation (a different but valid pose, timing, or contact that can be matched) from a clear generation error such as swapped or drifted identity, an extra or missing prop, or a wrong plot event. For a valid variation, record the conflict and follow narrative-continuity: match the actual on-screen state or flag an authorized repair. Do not silently adopt an obvious identity or plot mistake as story truth; flag it and choose a clean frame or authorized repair instead.

## Example: multi-shot cup handover

Fictional canvas `episode01`. `keyframe07` is the adopted opening still and `shot07` is the previous adopted clip. The cafe shot is a fixed medium two-shot with Alice (`alice/winter`, screen left) and Bob (screen right) at a cafe table: Alice's right hand grips the handle of the single upright cup and Bob's left palm is already flat under its base in shared contact at the opening; both gaze at the cup; overcast daylight falls from frame left. They share weight before release. The medium framing crops the feet, so no support foot can be claimed from these frames.

1. Request canonical identity and coarse samples, including `#last` if evaluating the tail:
   `view_reference({"canvas":"episode01","references":["alice/winter#image","shot07#at=70%","shot07#at=90%","shot07#last"]})`
2. Illustrative returned evidence: `alice/winter#image` is the canonical still. `shot07#at=70%` shows both hands supporting the upright cup. `shot07#at=90%` shows Alice's right fingers already clear of the handle while Bob's left palm supports the base. `shot07#last` was requested and returned motion-blurred with a half-blink, so it is not used as the handover proof and the exact final frame remains unverified.
3. Request closer samples at the motion boundary: `["shot07#at=84%","shot07#at=88%","shot07#at=92%"]`. The release boundary falls between the 88% and 92% samples. Infer Alice's right hand withdrawing back toward herself on screen left at a moderate rate from the clear frames; exact speed is uncertain. Support foot is uncertain because the feet are cropped in this medium shot. Bob's left palm supports the base throughout. Sparse samples do not prove the release is smooth throughout; smoothness is unchecked unless playback or validated dense sampling confirms it.
4. Record the **sampled ending** as the last clearly inspected state (not proof of the true final frame): Bob screen right's left hand is the sole support, the cup stays upright, Alice screen left's right hand is withdrawn back toward herself on screen left, both gazes remain on the cup, and the fixed medium two-shot and overcast light from frame left continue. Plan the **next pose** for `shot08`: open on the same screen sides and axis, Bob screen right's left hand supporting the upright cup on the cafe table, Alice screen left's right hand withdrawn at her side on screen left, both still looking at the cup, with the same fixed medium framing and overcast light from frame left. If the storyboard intended both hands to still support at the opening of `shot08`, record the actual-versus-intent conflict and repair `shot07` only after compute authorization. If using an earlier clean handover frame than the outgoing clip's end, either trim `shot07` at that handover or state the intentional overlap so `shot08` does not jump backward; note any uncertainty left by the unverified final frames.

## Prevent identity drift

- Anchor continuation decisions to canonical entity or variant images, and inspect those frames next to the sampled ending. Do not copy an ending frame forward only because it is `#last`.
- If the face or costume drifts in the tail, choose a crisp earlier handover frame within the same action or build an image-generation re-anchor bridge as described in long-video-chaining (Topology B). That generation and any retry require explicit compute approval.
- Keep the observed facts, inferences, and uncertainties together with the selected handover address. When generation is authorized, wire the chosen frame or reference separately; viewing never binds it.

## Pitfalls

- Calling `view_reference` without `canvas` for local nodes, or wrapping addresses in `@{...}`.
- Sending more than 8 references in one call instead of batching, or ignoring an explicitly omitted item.
- Re-requesting labelled images that are already current instead of requesting only missing, stale, or ambiguous frames.
- Starting with a dense blind sample set, or trusting `#last` when it is blurred, blinking, or occluded; claiming `#last` is blurred without having requested it.
- Treating percentage samples as exact times without using the returned frame index/time, or using `#t=` before timing is known.
- Reporting direction, velocity, pose, or support foot as fact when the frames are sparse, cropped, or ambiguous.
- Claiming smooth motion, continuous contact, lip sync, or audio from sparse frames.
- Equating the sampled ending with the true end, or auto-adopting an identity drift or plot mistake as canon.
- Assuming viewing a frame binds it to a generation request or authorizes a retry.
- Starting a continuation from a drifted identity instead of a canonical reference or approved re-anchor.
- Choosing an earlier handover frame without trimming the outgoing clip or stating the intended overlap.

## Checks

- [ ] `canvas` is set for local nodes; 1–8 unbraced addresses per call; percentages precede known timing; current labelled images are reused and omissions and duplicates handled.
- [ ] Actual adopted output and opening still were inspected; labels, frame indices/times, and video facts are recorded.
- [ ] Coarse adaptive percentages were followed by closer samples at the motion boundary; `#last` was requested before any blur claim and was not chosen blindly.
- [ ] Direction, velocity, pose, support foot (or marked uncertain when cropped), and handover state are reported with observed/inferred/uncertain/unchecked labels.
- [ ] Sparse frames are not presented as proof of smoothness, sync, or audio; the sampled ending is not treated as proof of the true final frame.
- [ ] Canonical identity was compared; drift or a clear plot mistake is flagged rather than silently propagated or auto-adopted.
- [ ] Sampled ending and next pose are explicit; conflicts with story intent are recorded; any earlier handover frame is trimmed or explicitly explained as intentional overlap; viewing remains separate from media binding and compute authorization.
