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

Inspect selected frames from previous adopted clips and adopted stills to infer actual movement, pose, support, and handover state before drafting a continuation or next shot. Owns read-only frame sampling and movement inference. Visual review of a new result uses the same interface; story-state reconciliation belongs to `narrative-continuity`.

## Shared interface: `view_reference`

```text
view_reference({"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]})
```

- Pass 1–8 unbraced semantic addresses; never wrap them in `@{...}`. `canvas` is required for local nodes such as `shot07` or `keyframe07`; entity, variant, and `media:imports/...` addresses are accepted.
- Selectors include `#first`, `#last`, `#f=0` (zero-based frame index), `#t=2.5s`, and `#at=50%`; they work on adopted outputs, entities/variants and media paths. Use percentages before timing is known, then the returned frame index/time for `#t=`/`#f=` or closer `#at=` samples.
- The result returns ordered labelled images, each with source address, actual frame index/time and available video facts. Omitted items are explicit omissions and count as not inspected; duplicate addresses refer back to their earlier item.
- Reuse labelled images already current in context; request only missing, stale, or ambiguous frames. Viewing is read-only and separate from binding media to generation: it adds no slot, generates nothing, adopts nothing and authorizes no retry. When generation is separately authorized, choose and bind roles deliberately with `long-video-chaining`/`reference-binding`; only the user adopts a result.
- Never claim visual inspection from text, metadata, filename, path, or earlier summary. If the tool is unavailable, fails, or omits an item, state what was not inspected.

## Adaptive sampling procedure

1. **Scope first.** Read the relevant script, storyboard, previous events, current and next beats, and last relevant appearances even if nonadjacent. Confirm which previous adopted clip or opening still applies and pass its `canvas` for a local node; inspect the actual adopted output or opening image, not only the intended prompt.
2. **Start coarse with adaptive percentages.** Choose a few samples where the action likely changes (for example `#at=10%`, `#at=50%`, `#at=90%`), not a blind dense grid, and do not assume `#last` is the ending state.
3. **Find the motion boundary.** Compare labelled frames for a change in pose, contact, direction or support; request closer samples around that boundary (for example move from `#at=70%`/`#at=90%` to `#at=84%`/`#at=88%`/`#at=92%`), then use `#t=` or `#f=` once timing is known.
4. **Treat `#last` as one candidate.** Request it when evaluating the tail and do not claim it is blurred, omitted, or different without requesting it. Final frames are often motion-blurred, half-blinking, occluded, or past the beat; read the returned index/time, inspect preceding crisp frames, and note when `#last` is blurred, omitted, or shows an unexpected pose.
5. **Track identity.** Include a canonical entity/variant image such as `alice/winter#image` in the call or compare in a paired call; check face shape, hairline, build, wardrobe and anchors. A drifted frame is not a reliable handover: choose a cleaner earlier frame or plan a re-anchor bridge only after `long-video-chaining` and explicit compute approval; never auto-adopt identity drift or a clear plot mistake as canon.

## Infer movement and handover state

Label each inference **observed** (clear sampled frame evidence with address and index/time), **inferred** (movement supported by consecutive frames), **uncertain** (blur, occlusion, crop, or too few samples), or **unchecked** (not inspected). The sampled ending is the last clearly inspected sampled state, not proof of the true final frame.

Report screen/world **direction** between consecutive labelled frames, separating camera motion from subject motion using fixed landmarks; approximate **velocity and acceleration** only from clear distinct samples and actual frame times, stating uncertainty. Describe **pose**: torso facing, head/gaze direction, arm/hand positions, grip, object orientation, contact. For **support foot and weight**, state the planted foot, heel-flat-toe-off phase and weight-shift direction when visible; if feet are cropped, occluded, or blurred, write "support foot uncertain" and carry it forward. For **handover state**, record ending position/facing, hands and contact, held objects and count, prop state, action progress, gaze and visible performance, camera/framing/axis/light state at the cut, direction and velocity at the cut, support foot when visible/uncertain, and persistent state from earlier scenes; check against script, storyboard and current/next beats.

Distinguish **actual versus intent**: a valid realized variation (different but valid pose, timing, contact) can be matched, while swapped/drifted identity, an extra/missing prop or wrong plot event is a generation error. Record the conflict and follow `narrative-continuity`: match the actual valid state or flag an authorized repair; do not silently adopt an identity or plot mistake, and flag it while choosing a clean frame or authorized repair.

## Prevent identity drift

Anchor continuation decisions to canonical entity or variant images inspected beside the sampled ending; do not copy an ending frame forward only because it is `#last`. If face/costume drifts in the tail, choose a crisp earlier handover frame in the same action or build an image-generation re-anchor bridge per `long-video-chaining` (Topology B), with explicit compute approval. Keep observed facts, inferences and uncertainties together with the selected handover address; when generation is authorized, wire the chosen frame/reference separately — viewing never binds it. If an earlier clean handover frame is used, trim the outgoing clip there or state the intentional overlap so the next shot does not jump backward.

## Pitfalls

Calling `view_reference` without `canvas` for local nodes or wrapping addresses in `@{...}`; sending more than 8 references per call or ignoring an omission; re-requesting already-current images; trusting blurred `#last` or claiming it is blurred without requesting it; treating percentage samples as exact times; reporting direction/velocity/pose/support as fact from sparse, cropped or ambiguous frames; claiming smooth motion/contact/sync/audio from sparse frames; equating the sampled ending with the true end; auto-adopting identity drift/plot mistakes; assuming viewing binds a frame or authorizes retry.
