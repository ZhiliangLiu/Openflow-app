---
name: long-video-chaining
description: 'Multi-segment long takes and clip chaining in Openflow: shots over 15s, exceeding a single-generation cap, manual clip stitching with character/face/scene consistency, per-clip first-frame vs reference decisions, clean handover frames, keyframe re-anchoring, and sequence ordering. Use for "long take", "long video stitching", "over 15 seconds", "one continuous take", "continue the previous video", "keep the character from drifting", "chain video clips", "extend video beyond 15s".'
metadata:
  version: "2.0.0"
  displayName: Long video chaining & continuity
  author: Openflow
---

# Long Video Chaining & Continuity

How to plan and wire multi-segment long takes without identity drift or visible seam damage. This skill owns chaining and continuity strategy only.

The XML snippets below are **source examples**, not compiled model output: write semantic `@{...}` references in `<prompt>` and unbraced semantic addresses in `<inputs>` targets, and follow [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md) for exact syntax. For inspecting candidate handover frames in an adopted clip, use the `video-analysis` skill; for matching adjacent pose, camera motion, and the next opening pose, use the `shot-continuity` skill; for reviewing generated frames against intended facts, use the `visual-review` skill. These are direct conditional pointers, not prerequisites for using this skill. Reuse labelled images already current in context and request only missing, stale, or ambiguous frames when inspecting.

## 1. Layering & Decoupling

Treat three layers as independent contracts:

- **Wiring / reference topology**: `<inputs>` roles, per-clip opening-role choice, handover frame choice, `sequence` vs `first-frame`, and optional re-anchor bridge nodes live in the clip generation node XML files under `canvases/<canvas>/nodes/<id>.xml`.
- **Protocol syntax**: exact XML elements and `@{...}` / `#selector` / frame-selector syntax have single owners: [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md). Do not restate or fork that syntax here.
- **Shot action / prompting**: model-specific block order, action beats, camera, lighting, sound and prompt constraints have one owner: [video-prompting](../video-prompting/SKILL.md) and its model rule files.

Consequences:

- Changing a handover frame (`#last` → `#t=...` / `#f=...`), swapping `first-frame` ↔ `sequence`, or switching the video model must not require rewriting the shot's action choreography.
- Revising action beats or camera language in `<prompt>` must not break the wiring in `<inputs>`.
- Keep every clip's action, lens and lighting prompts self-contained; let wiring carry continuity between clips, not copy-pasted "continue from previous clip" wording.

## 2. Model Physics, Roles & Decision Tree

**The role an image gets depends on what the image is.**

- A composed, inspected opening keyframe that shows what frame 0 should look like → `first-frame`. This is the strongest tool for composition and face consistency.
- Character portraits / canonical looks, scene or location sheets, prop sheets → `reference-image`.
- The previous clip's tail frame → an ordinary `reference-image` **by default**. Its job is scene layout, blocking, wardrobe, lighting and colour continuity, not frame 0.

| Path | Roles | Physics | When to use |
| --- | --- | --- | --- |
| **FL2V (First/Last-frame to Video)** | `first-frame`, optional `last-frame` | Uses the supplied opening frame for frame 0 where the active schema provides this mode. A crisp handover frame from the same action can give a continuous one-take seam. | A composed, verified opening still; or a tail frame only after the decision tree below reaches Topology A. |
| **R2V (Reference to Video)** | `reference-image`, `reference-video`, `audio-reference` | Semantic appearance or action conditioning only. Frame 0 is regenerated and may differ from the supplied reference in pose, framing, or appearance; there is no fixed drift percentage to assume. Hard-splicing after `#last` can create a visible jump cut unless a cut or occlusion hides the seam. | Default for a previous tail frame, cuts, reverse shots, new faces, action transfer, voice/audio continuity, or when a cut or occlusion hides the seam. |

For chapter titles, time/place stamps, photo push-ins, and freeze-frame captions between chained clips, prefer the free local title-card video model (`provider="openflow-local" model="title-card"`) instead of spending a generative generation; see [video-prompting · Local title cards](../video-prompting/SKILL.md#local-title-cards) for its literal prompt rule and parameters.

**Role exclusivity is schema-defined.** Some models expose separate frame and reference modes, and some schemas reject combining `first-frame` / `last-frame` with `reference-image` / `reference-video` / `audio-reference` on the same `<video-gen>` node. Check the active model schema, the Inspector capability strip, and compiler diagnostics before wiring; do not rely on a model name or a remembered weight list. Where the schema forbids mixing, NEVER bind those roles together on one node: pick one mode for that node, or use a bridge `<image-gen>` node or a separate segment when both continuity and reference conditioning are needed. Also do not assume a fixed drift amount; inspect the actual generated frames.

**Anti-patterns**: binding `shot01#last` as `first-frame` by default — especially across a cut or when a face identifiable later in the new clip is absent, turned away, tiny or blurred in that frame. Fixed frame 0 then forces the model to invent that face from text, accumulates motion blur and compression damage clip after clip, and locks the opening composition. Equally, feeding `shot01#last` as an ordinary reference while writing "this is your first frame" and expecting a zero-jump seamless one-take is wrong: that is R2V conditioning, not a first-frame lock; frame 0 is regenerated and may differ.

**Decision tree (apply per clip).** In real editing most adjacent shots are cuts; a seamless continuation is the minority.

1. **Cut?** Is this a continuous take — same camera setup, no cut (no change of angle, shot size or reverse shot), no time jump, and the new clip literally continues the previous motion? If no, stop: tail frame → ordinary reference; use a composed opening still as `first-frame` if the shot needs a controlled opening, otherwise R2V with canonical references (Topology C).
2. **Face inventory.** List every face identifiable anywhere in the new clip. Inspect the chosen handover frame with `view_reference`; only faces that are frontal or 3/4, sharp and large enough in that frame count as already present. Turned away, occluded, tiny or blurred faces count as new faces.
3. **Frame quality.** Is the handover frame sharp, with no heavy motion blur, smear, morphing or compression damage? If the exact last frame fails, pick the nearest clean frame near the end, or fall back to reference. Request `#last` before judging the tail; never claim it is blurred without requesting it, and remember that sparse samples do not prove smoothness.
4. **All three pass** → bind the handover frame as `first-frame` (Topology A). Otherwise continue.
5. **New face (condition 2 fails)?** Default: no `first-frame`. Bind the tail frame as an ordinary reference plus the new character's canonical portrait, plus portraits of characters already present if slots allow. Plan a cut, or an occlusion/entrance, at the seam. Only two exceptions keep a `first-frame`, both gated on the selected model's actual input roles (read its schema; never assume):
   - a. The model explicitly accepts `first-frame` together with reference images, and the new face's portrait is bound as a reference.
   - b. The new face ends the clip clearly visible and the model supports `last-frame`; use a pre-composed, verified end still as `last-frame`.
6. **New face in frame from frame 0 and strict consistency needed** → compose an opening still containing everyone (bridge `<image-gen>` from the canonical portraits plus the tail frame as layout reference), inspect it with `view_reference`, and use that still as `first-frame` (Topology B). This is the generated-keyframe case, not the tail-frame case.
7. **Cut or bad frame quality** → tail frame is an ordinary reference; use a composed opening keyframe as `first-frame` if the shot needs a controlled opening (Topology B/C).

**Quality and duration**:

- For multi-segment chaining, prefer the higher-quality tier exposed by the active schema over a low-step variant, to reduce appearance drift between segments.
- When fewer splices matter more than model-specific features and the active schema allows a longer per-generation clip, a longer cap can turn a two-seam sequence into one generation; verify the actual cap rather than assuming a number.
- Check the active model's schema and capability strip in the Inspector before wiring: they list allowed roles, duration and other limits, quality tiers, and mutual-exclusion rules. When the UI or documentation supplies a different limit, use the current one.

## 3. Three Action-Agnostic Chaining Topologies

Use these minimal skeletons only as topology references; follow [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md) for complete syntax. All XML blocks in this section are source examples; compiled model-facing prompt text is shown in `video-prompting`, never copied back into source. Keep character names only inside quoted spoken dialogue; describe characters by stable visual role or appearance in prompts.

### Topology A — Seamless One-Take (`first-frame` Clean Handover Frame)

Entry conditions (all three must hold):

- **Continuous take**: same camera setup, no cut (no change of angle, shot size or reverse shot), no time jump; the new clip literally continues the previous motion.
- **Face inventory passes**: every face that will be identifiable anywhere in the new clip is already identifiable in the chosen handover frame (frontal or 3/4, sharp, large enough).
- **Frame quality passes**: the handover frame is sharp, with no heavy motion blur, smear, morphing or compression damage; if the exact last frame fails, use the nearest clean frame near the end or fall back to reference.

- Inspect actual sampled frames with the `video-analysis` skill (adaptive `#at=` percentages, then closer samples around the motion boundary) and choose the sharpest, clearest face-visible frame (`shot01#t=...`, `shot01#f=...`, `shot01#at=...`, or a named marker `shot01/handover`). Request `#last` before judging the tail; use it only when the actual tail evidence is crisp, never claim it is blurred without requesting it, and remember that sparse samples do not prove smoothness.
- If the chosen handover frame is earlier than the previous clip's final frame, either trim the outgoing clip at that handover point or state the intentional overlap so the next segment does not jump backward in time. Record which choice applies and note any uncertainty from unverified final frames.
- When every face identifiable in the new clip is visible in the handover frame and the node actually binds that frame as `first-frame` under a schema that supports it, `first-frame` alone is the strongest identity lock. Viewing the frame, linking `sequence`, or writing prose does not send it to generation. Keep `<inputs>` to `first-frame` only and spend `<prompt>` on continuing motion, camera, lighting and sound.
- In an FL2V source prompt, use prose visual-role wording such as `the woman in the grey wool coat` (or a description-only `@{linxiao/default#desc}` when its description is the anchor you want) instead of a bare `@{linxiao/default}`: a bare entity reference binds the primary image and can violate exclusive role groups or add a competing reference. Apply the same rule to the Topology B video prompt.

```xml
<video-gen id="shot02" name="Shot 02 continuation">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="first-frame" target="shot01#t=4.2s" />
  </inputs>
  <prompt>The woman in the grey wool coat lowers the letter to the cafe table with her right hand, then looks toward the window; medium shot at eye level, about 29° diagonal field of view, fixed camera, overcast daylight from frame left, rain on the window.</prompt>
</video-gen>
```

This example qualifies because the fixed camera and action continue without a cut or time jump, the existing face is sharp in the inspected handover frame, and no new face enters. Use the Inspector Inputs panel (or the canvas video wire picker) to switch `#last` to a specific time, frame or ratio without editing the action prompt. The target grammar remains unbraced and is owned by the protocol.

### Topology B — Generated Opening Still / Re-Anchor Bridge (Image-Gen → `first-frame`)

- Use when the shot needs a controlled composed opening: a new face is in frame from frame 0 and strict consistency is needed, a cut or angle change needs a new view, identity drifted after several generations, or a back-to-front turn or new-character entrance needs re-anchoring. A composed still is what frame 0 should look like; it is not the previous clip's tail frame.
- Insert an `<image-gen>` bridge node that combines canonical entity portraits (`@{linxiao/default#image}` and others) with the upstream handover/tail frame (`@{shot01#...}`) used only as a layout reference when useful. For a new face from frame 0, include everyone who opens the clip. Ask the bridge to keep the upstream framing, lighting and pose while restoring canonical face, hairstyle and costume details, or to composite an entering character into the scene from its portrait. Inspect the generated bridge image with `view_reference` before using it; the result is not guaranteed to preserve every pixel or framing detail, so repair only the failed dimension under the normal retry and compute-approval rules.
- Feed the approved bridge image into the next `<video-gen>` as `first-frame` (FL2V). Do not put both the bridge image and reference-media roles into the same node when the schema forbids mixing; check the active schema and capability strip first.

```xml
<image-gen id="shot04-keyframe" name="Shot 04 opening still">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <prompt>Use @{shot03#t=4.2s} only for the cafe room layout, camera side, overcast light and colour. Compose the opening still: on frame left, @{linxiao/default#image} as the woman in the grey wool coat sits at the table facing frame right, right hand resting beside a cup; on frame right, @{zhou/default#image} as the man in the dark coat sits facing frame left, hands flat on the table. Medium two-shot at eye level, both faces sharp and visible; fixed camera.</prompt>
</image-gen>

<video-gen id="shot04" name="Shot 04">
  <params provider="studio" model="video-preview" duration="6" />
  <inputs>
    <ref role="first-frame" target="shot04-keyframe" />
  </inputs>
  <prompt>The woman in the grey wool coat lifts the cup with her right hand while the man in the dark coat watches from across the table; medium two-shot at eye level, fixed camera, overcast daylight from frame left.</prompt>
</video-gen>
```

Here the new clip opens with a man whose face the previous tail frame does not show clearly, so the still is composed from the two portraits with the tail frame as layout reference and verified before being bound as `first-frame`.

### Topology C — Cut, New Face, Reverse Shot, Voice & Audio Continuity (`sequence` + R2V)

- Default when a hard cut, push-in, over-the-shoulder angle or occlusion hides the splice, when a new face enters, or when voice timbre/audio continuity matters more than a locked opening frame; do not force FL2V. The tail frame is an ordinary reference for layout, blocking, wardrobe, lighting and colour, not frame 0. When a new face is not identifiable in the tail frame, include that character's canonical portrait and plan a cut, or an occlusion/entrance, at the seam; if the face is on screen from frame 0 and strict consistency is needed, use Topology B.
- Link `role="sequence"` to keep storyboard/canvas ordering without passing pixels or creating a media dependency. A `sequence` link emits zero media slots, does not pollute the prompt, does not conflict with model role rules, and does not block running the downstream node before the upstream exists. It projects as a dashed secondary canvas edge and participates in left-to-right canvas arrangement and film assembly ordering.
- Pair canonical entity references in `<prompt>` (and/or `reference-video` or `audio-reference` in `<inputs>`) with the new shot wording. Use R2V roles only, never alongside `first-frame` / `last-frame` on a model whose schema forbids mixing. The inline `@{linxiao/default#image}` and `@{zhou/default#image}` references below supply the R2V slots, while the `sequence` link passes no media slot, so no exclusive-role group is mixed.

```xml
<video-gen id="shot08" name="Cut to the table">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="sequence" target="shot07" />
  </inputs>
  <prompt>Cut to a wider angle across the cafe table: @{shot07#last} supplies only the room layout, table position, lighting and colour; @{linxiao/default#image} supplies only the woman's face, hair and grey wool coat; @{zhou/default#image} supplies only the man's face, short dark hair and black apron. The woman in the grey wool coat sits at the table facing frame right; the man in the black apron enters from the counter at frame left and sets a glass beside her cup. Medium two-shot at eye level, fixed camera, overcast daylight from frame left, quiet cafe room tone.</prompt>
</video-gen>
```

In this cut the new face is not identifiable in the tail frame, so the default applies: no `first-frame`; the tail frame is an ordinary reference for layout and continuity, and canonical portraits supply identity.

## 4. Pre-Delivery Chaining Self-Check

Before handing off a long-video chain, verify each item and state its basis:

- Role matches image type: a composed, inspected opening still is `first-frame`; portraits, canonical looks and scene/prop sheets are references; the previous tail frame is an ordinary reference by default.
- Any tail frame bound as `first-frame` is a qualifying Topology A continuous take (same camera setup, no cut or time jump), its face inventory covers every face identifiable anywhere in the new clip, and the inspected handover frame is sharp with no heavy motion blur, smear, morphing or compression damage. `#last` was requested before any blur claim; sparse samples are not treated as proof of smooth motion.
- New faces (absent, turned away, occluded, tiny or blurred in the handover frame) are not forced into a tail-frame `first-frame`; the chosen path is a cut/occlusion with the tail frame as reference plus canonical portraits, a composed verified opening still, or one of the schema-gated exceptions with the model's actual roles checked.
- Zero `first-frame` / `last-frame` + `reference-image` / `reference-video` / `audio-reference` conflicts on any node whose schema forbids mixing; the active role schema, limits, and quality tier were checked, and each example's prompt references do not add conflicting media bindings (prose visual-role wording and `#desc` are text-only while a frame role is bound).
- An earlier handover frame than the outgoing clip's end is matched by trimming the outgoing clip at that point or by a stated intentional overlap, with no temporal jump.
- Wiring is decoupled from action copy: changing frame/role/model does not require rewriting the performance or camera wording.
- Every segment is a sealed file: lighting direction, lens/focal lock, geography and spatial constants are restated in each segment's `<prompt>` per `video-prompting`; no "same as above" or "continue from previous clip" text.
- A `sequence` link is used only for ordering, never expected to pass a frame; FL2V uses a composed verified opening still, a qualifying handover frame, or an approved image-gen re-anchor bridge; R2V is the default for cuts, new faces, or semantic conditioning that hides the seam.
- Actual opened image and sampled previous ending (the last clearly inspected state, not assumed true end) were used for the next pose; any actual-versus-intent conflict is recorded per narrative-continuity, and character/face/costume continuity is anchored to canonical entity references at any re-anchor bridge or R2V cut.
- No extra retry or repair was generated without explicit compute authorization.
