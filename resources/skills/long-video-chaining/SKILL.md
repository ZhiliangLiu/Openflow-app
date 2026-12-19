---
name: long-video-chaining
description: 'Multi-segment long takes and clip chaining in Openflow: shots over 15s, exceeding a single-generation cap, manual clip stitching with character/face/scene consistency, per-clip first-frame vs reference decisions, clean handover frames, keyframe re-anchoring, and sequence ordering. Use for "long take", "long video stitching", "over 15 seconds", "one continuous take", "continue the previous video", "keep the character from drifting", "chain video clips", "extend video beyond 15s".'
metadata:
  version: "2.0.0"
  displayName: Long video chaining & continuity
  author: Openflow
---

# Long Video Chaining & Continuity

Plan and wire multi-segment long takes without identity drift or visible seam damage. This skill owns chaining and continuity strategy only. All XML snippets are **source examples**, not compiled output: write semantic `@{...}` references in `<prompt>` and unbraced targets in `<inputs>` per [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md). Use `video-analysis` for candidate handover frames, `shot-continuity` for adjacent state, and `visual-review` for generated frames as conditional pointers. Reuse labelled images already current in context and request only missing, stale or ambiguous frames.

## 1. Layering & Decoupling

Three layers are independent contracts: **wiring/topology** (`<inputs>` roles, opening-role choice, handover frame, `sequence` vs `first-frame`, optional re-anchor bridges in `canvases/<canvas>/nodes/<id>.xml`); **protocol syntax** ([protocol/gen-node](../protocol/gen-node/SKILL.md), [protocol/mentions](../protocol/mentions/SKILL.md)); and **shot action/prompting** ([video-prompting](../video-prompting/SKILL.md)). Changing a handover frame (`#last` → `#t=...` / `#f=...`), swapping `first-frame` ↔ `sequence` or switching model must not require rewriting choreography, and revising beats/camera wording must not break `<inputs>`. Keep every clip's action, lens and lighting prompts self-contained; let wiring carry continuity, not "continue from previous clip" wording.

## 2. Model Physics, Roles & Decision Tree

**The role an image gets depends on what the image is.** A composed, inspected opening keyframe showing what frame 0 should look like → `first-frame` (strongest tool for composition and face consistency). Character portraits/canonical looks, scene or location sheets and prop sheets → `reference-image`. The previous clip's tail frame → an ordinary `reference-image` **by default**, carrying scene layout, blocking, wardrobe, lighting and colour continuity, not frame 0.

| Path | Roles | Physics | When to use |
| --- | --- | --- | --- |
| **FL2V (First/Last-frame to Video)** | `first-frame`, optional `last-frame` | Uses the supplied opening frame for frame 0 where the active schema provides this mode. A crisp handover frame from the same action can give a continuous one-take seam. | A composed, verified opening still; or a tail frame only when the decision tree reaches Topology A. |
| **R2V (Reference to Video)** | `reference-image`, `reference-video`, `audio-reference` | Semantic appearance or action conditioning only. Frame 0 is regenerated and may differ in pose, framing or appearance; there is no fixed drift percentage. Hard-splicing after `#last` can create a visible jump cut unless a cut or occlusion hides the seam. | Default for a previous tail frame, cuts, reverse shots, new faces, action transfer, voice/audio continuity, or when a cut or occlusion hides the seam. |

For chapter titles, time/place stamps, photo push-ins and freeze-frame captions between chained clips, prefer the free local title-card model (`provider="openflow-local" model="title-card"`) over a generative generation; see [video-prompting · Local title cards](../video-prompting/SKILL.md#local-title-cards).

**Role exclusivity is schema-defined.** Check the active model schema, Inspector capability strip and compiler diagnostics; do not rely on a model name or remembered weight list. Some models reject combining `first-frame`/`last-frame` with `reference-image`/`reference-video`/`audio-reference` on one `<video-gen>` node. Where forbidden, never bind those roles on one node: pick one mode, or use a bridge `<image-gen>` node or separate segment when both continuity and reference conditioning are needed. Do not assume a drift amount; inspect actual frames.

**Anti-patterns:** binding `shot01#last` as `first-frame` by default — especially across a cut or when a face identifiable later in the clip is absent, turned away, tiny or blurred there. Fixed frame 0 then forces the model to invent that face from text, accumulates blur/compression damage clip after clip, and locks the opening composition. Conversely, feeding `shot01#last` as a plain reference while writing "this is your first frame" and expecting a zero-jump one-take is wrong: that is R2V conditioning, not a first-frame lock; frame 0 is regenerated.

**Decision tree (apply per clip).** In real editing most adjacent shots are cuts; seamless continuation is the minority.

1. **Cut?** Is this a continuous take — same camera setup, no cut (no change of angle, shot size or reverse shot), no time jump, and the new clip literally continues the previous motion? If no, stop: tail frame → ordinary reference; use a composed opening still as `first-frame` if the shot needs a controlled opening, otherwise R2V with canonical references (Topology C).
2. **Face inventory.** List every face identifiable anywhere in the new clip. Inspect the chosen handover frame with `view_reference`; only faces frontal or 3/4, sharp and large enough in that frame count as already present. Turned away, occluded, tiny or blurred faces count as new faces.
3. **Frame quality.** Is the handover frame sharp, with no heavy motion blur, smear, morphing or compression damage? If the exact last frame fails, pick the nearest clean frame near the end or fall back to reference. Request `#last` before judging the tail; never claim it is blurred without requesting it, and sparse samples do not prove smoothness.
4. **All three pass** → bind the handover frame as `first-frame` (Topology A). Otherwise continue.
5. **New face (condition 2 fails)?** Default: no `first-frame`. Bind the tail frame as an ordinary `reference-image` (usable as a layout reference) plus the new character's canonical portrait, plus portraits of characters already present if slots allow. Plan a cut, or an occlusion/entrance, at the seam. If the new face is visible from frame 0, prefer the composed opening still in step 6 over forcing the tail frame as `first-frame`. Only two exceptions keep a `first-frame`, both gated on the selected model's actual input roles (read its schema; never assume):
   - a. The model explicitly accepts `first-frame` together with reference images, and the new face's portrait is bound as a reference.
   - b. The new face ends the clip clearly visible and the model supports `last-frame`; use a pre-composed, verified end still as `last-frame`.
6. **New face in frame from frame 0** → compose an opening still containing everyone (bridge `<image-gen>` from canonical portraits plus the tail frame as layout reference), inspect with `view_reference`, and use that still as `first-frame` (Topology B). This is the generated-keyframe case, not the tail-frame case.
7. **Cut or bad frame quality** → tail frame is an ordinary reference; use a composed opening keyframe as `first-frame` if the shot needs a controlled opening (Topology B/C).

**Quality and duration:** prefer the higher-quality tier exposed by the active schema. If a longer per-generation cap is allowed and fewer splices matter more, one longer generation can replace two seams (verify the actual cap). Check the schema and capability strip for roles, limits, quality tiers and mutual-exclusion rules; current UI or docs override.

## 3. Three Action-Agnostic Chaining Topologies

Use these skeletons only as topology references; follow [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md) for complete syntax. Keep character names only inside quoted spoken dialogue; describe characters by a fixed visual anchor phrase and stable visual role in prompts (rules in `promptWriting`).

### Topology A — Seamless One-Take (`first-frame` Clean Handover Frame)

Entry conditions (all three must hold): **continuous take** (same camera setup, no cut or change of angle/shot size/reverse shot, no time jump, new clip literally continues previous motion); **face inventory passes** (every face identifiable anywhere in the new clip is already identifiable in the chosen handover frame — frontal or 3/4, sharp, large enough); **frame quality passes** (sharp, no heavy motion blur, smear, morphing or compression damage; if exact last frame fails, use nearest clean frame near end or fall back to reference).

- Inspect actual sampled frames with `video-analysis` (adaptive `#at=` percentages, then closer samples around the motion boundary) and choose the sharpest, clearest face-visible frame (`shot01#t=...`, `shot01#f=...`, `shot01#at=...` or named marker `shot01/handover`). Request `#last` before judging the tail; use it only when actual tail evidence is crisp, never claim it is blurred without requesting it, and remember sparse samples do not prove smoothness. If the handover frame is earlier than the previous clip's final frame, trim the outgoing clip at that handover or state the intentional overlap so the next segment does not jump backward; record which applies.
- When every face identifiable in the new clip is visible in the handover frame and the node binds that frame as `first-frame` under a supporting schema, `first-frame` alone is the strongest identity lock; viewing, `sequence` or prose does not send it. Keep `<inputs>` to `first-frame` only and spend `<prompt>` on continuing motion, camera, lighting and sound.
- In an FL2V source prompt use prose visual-role wording such as `the woman in the grey wool coat` (or description-only `@{linxiao/default#desc}` when its description is the anchor) instead of bare `@{linxiao/default}`, which binds the primary image and can violate exclusive role groups or add a competing reference. Apply the same rule to Topology B video prompts.

```xml
<video-gen id="shot02" name="Shot 02 continuation">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="first-frame" target="shot01#t=4.2s" />
  </inputs>
  <prompt>The woman in the grey wool coat lowers the letter to the cafe table with her right hand, then looks toward the window; medium shot at eye level, about 29° diagonal field of view, fixed camera, overcast daylight from frame left, rain on the window.</prompt>
</video-gen>
```

The fixed camera and action continue without cut or time jump, the existing face is sharp in the inspected handover frame, and no new face enters. Use the Inspector Inputs panel (or canvas video wire picker) to switch `#last` to a specific time, frame or ratio without editing the action prompt; target grammar remains unbraced and protocol-owned.

### Topology B — Generated Opening Still / Re-Anchor Bridge (Image-Gen → `first-frame`)

- Use for a controlled composed opening: a new face visible from frame 0 (especially with strict consistency), a cut/angle needing a new view, identity drift after several generations, or a back-to-front turn/new-character entrance needing re-anchoring. A composed still is what frame 0 should look like, not the previous clip's tail frame.
- Insert an `<image-gen>` bridge combining canonical entity portraits (`@{linxiao/default#image}` and others) with the upstream handover/tail frame (`@{shot01#...}`) used only as layout reference when useful; for a new face from frame 0 include everyone who opens the clip. Ask the bridge to keep upstream framing, lighting and pose while restoring canonical face, hairstyle and costume, or composite an entering character from its portrait. Inspect the bridge with `view_reference` before use; it may not preserve every pixel/framing detail, so repair only the failed dimension under normal retry and compute-approval rules.
- Feed the approved bridge into the next `<video-gen>` as `first-frame` (FL2V); do not put both bridge and reference-media roles on one node when the schema forbids mixing (check the active schema and capability strip first).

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

Here the new clip opens with a man whose face the previous tail frame does not show clearly, so the still is composed from two portraits with the tail frame as layout reference and verified before being bound as `first-frame`.

### Topology C — Cut, New Face, Reverse Shot, Voice & Audio Continuity (`sequence` + R2V)

- Default when a hard cut, push-in, over-the-shoulder angle or occlusion hides the splice, when a new face enters, or when voice timbre/audio continuity matters more than a locked opening frame; do not force FL2V. The tail frame is an ordinary reference for layout, blocking, wardrobe, lighting and colour, not frame 0. When a new face is not identifiable in the tail frame, include that character's canonical portrait and plan a cut or occlusion/entrance at the seam; if the face is on screen from frame 0 and strict consistency is needed, use Topology B.
- Link `role="sequence"` for storyboard/canvas ordering without passing pixels or creating a media dependency: zero media slots, no prompt text, no role conflict, no execution dependency; it projects as a dashed secondary edge and participates in left-to-right arrangement and film assembly ordering.
- Pair canonical entity references in `<prompt>` (and/or `reference-video` or `audio-reference` in `<inputs>`) with the new shot wording. Use R2V roles only, never alongside `first-frame`/`last-frame` on a schema that forbids mixing. The inline `@{linxiao/default#image}` and `@{zhou/default#image}` references below supply R2V slots while `sequence` passes no media slot, so no exclusive-role group is mixed.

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

- Role matches image type: composed inspected opening still = `first-frame`; portraits/canonical looks and scene/prop sheets = references; previous tail frame = ordinary reference by default. Any tail frame bound as `first-frame` is a qualifying Topology A continuous take whose face inventory covers every face identifiable anywhere in the new clip and whose inspected handover frame is sharp (no heavy motion blur, smear, morphing or compression damage); `#last` was requested before any blur claim.
- New faces (absent, turned away, occluded, tiny or blurred in the handover frame) are not forced into a tail-frame `first-frame`; the chosen path is a cut/occlusion with tail reference plus canonical portraits, a composed verified opening still, or a schema-gated exception with the model's actual roles checked.
- Zero `first-frame`/`last-frame` + `reference-image`/`reference-video`/`audio-reference` conflicts on any node whose schema forbids mixing; active role schema, limits and quality tier were checked, and prompt references add no conflicting media bindings (visual-role prose and `#desc` are text-only while a frame role is bound).
- Earlier handover frames match by trimming or stated intentional overlap with no temporal jump; wiring stays decoupled from action copy; every segment is a sealed file with lighting direction, lens/focal lock, geography and spatial constants restated per `video-prompting`; no "same as above" or "continue from previous clip" text.
- A `sequence` link is ordering only; FL2V uses a composed verified opening still, qualifying handover frame or approved image-gen bridge; R2V is default for cuts, new faces or semantic conditioning that hides the seam. Use the actual opened image and sampled previous ending (last clearly inspected state, not assumed true end); record actual-versus-intent conflicts per `narrative-continuity`, anchor identity to canonical references, and generate no extra retry without compute authorization.
