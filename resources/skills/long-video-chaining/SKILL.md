---
name: long-video-chaining
description: 'Multi-segment long takes and clip chaining in Openflow: shots over 15s, exceeding a single-generation cap, manual clip stitching with character/face/scene consistency, tail-frame handover, keyframe re-anchoring, and sequence ordering. Use for "long take", "long video stitching", "over 15 seconds", "one continuous take", "continue the previous video", "keep the character from drifting", "chain video clips", "extend video beyond 15s".'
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

- **Wiring / reference topology**: `<inputs>` roles, handover frame choice, `sequence` vs `first-frame`, and optional re-anchor bridge nodes live in the clip generation node XML files under `canvases/<canvas>/nodes/<id>.xml`.
- **Protocol syntax**: exact XML elements and `@{...}` / `#selector` / frame-selector syntax have single owners: [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md). Do not restate or fork that syntax here.
- **Shot action / prompting**: model-specific block order, action beats, camera, lighting, sound and prompt constraints have one owner: [video-prompting](../video-prompting/SKILL.md) and its model rule files.

Consequences:

- Changing a handover frame (`#last` → `#t=...` / `#f=...`), swapping `first-frame` ↔ `sequence`, or switching the video model must not require rewriting the shot's action choreography.
- Revising action beats or camera language in `<prompt>` must not break the wiring in `<inputs>`.
- Keep every clip's action, lens and lighting prompts self-contained; let wiring carry continuity between clips, not copy-pasted "continue from previous clip" wording.

## 2. Model Physics & Mode Selection

The chaining behavior depends on how the model consumes the reference:

| Path | Roles | Physics | When to use |
| --- | --- | --- | --- |
| **FL2V (First/Last-frame to Video)** | `first-frame`, optional `last-frame` | Uses the supplied opening frame for frame 0 where the active schema provides this mode. A crisp handover frame from the same action can give a continuous one-take seam. | Continuous one-take chaining and handover seams when the schema supports frame roles. |
| **R2V (Reference to Video)** | `reference-image`, `reference-video`, `audio-reference` | Semantic appearance or action conditioning only. Frame 0 is regenerated and may differ from the supplied reference in pose, framing, or appearance; there is no fixed drift percentage to assume. Hard-splicing after `#last` can create a visible jump cut unless a cut or occlusion hides the seam. | Angle cuts, reverse shots, action transfer, voice/audio continuity, or when a cut or occlusion hides the seam. |

For chapter titles, time/place stamps, photo push-ins, and freeze-frame captions between chained clips, prefer the free local title-card video model (`provider="openflow-local" model="title-card"`) instead of spending a generative generation; see [video-prompting · Local title cards](../video-prompting/SKILL.md#local-title-cards) for its literal prompt rule and parameters.

**Role exclusivity is schema-defined.** Some models expose separate frame and reference modes, and some schemas reject combining `first-frame` / `last-frame` with `reference-image` / `reference-video` / `audio-reference` on the same `<video-gen>` node. Check the active model schema, the Inspector capability strip, and compiler diagnostics before wiring; do not rely on a model name or a remembered weight list. Where the schema forbids mixing, NEVER bind those roles together on one node: pick one mode for that node, or use a bridge `<image-gen>` node or a separate segment when both continuity and reference conditioning are needed. Also do not assume a fixed drift amount; inspect the actual generated frames.

**Anti-pattern**: feeding `shot01#last` as a plain `reference-image` while writing "this is your first frame" and expecting a zero-jump seamless one-take. That is R2V conditioning, not a first-frame lock; frame 0 is regenerated and may differ.

**Optional reference-only example at a cut.** When a cut allows drift and does not require exact frame matching, and the active schema accepts enough image-reference slots, ordinary R2V references can carry the opening state, but they do not lock frame 0 or guarantee an exact match. Inspect multiple previous frames for the outgoing motion's timing and direction, then choose ONE sharp, suitable inspected still as an ordinary reference for opening pose, spacing, and physical contact, and add canonical portraits only for identity and wardrobe. Bind these inline in `<prompt>` with no duplicate `<inputs>` entries and no structured `first-frame` / `last-frame` role (ordinary R2V roles only, never mixing exclusive role groups); do not promise a seamless match, and verify early generated frames of the new opening when available. For stricter continuity plus identity, consider separately composing and verifying an approved opening still and binding it as `first-frame` (Topology B) instead of relying on reference-only conditioning; do not generate by default. This is not a global default. In the example, `@{shot01#last}` is used only if that inspected tail frame is sharp and suitable; otherwise choose another clear inspected frame at the intended cut, and the prompt opens still embracing then shows the scripted release by loosening, withdrawing the arms, and stepping apart.

```xml
<video-gen id="shot08" name="Post-cut embrace">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>In the kitchen, the two are still embracing: @{alice/default#image} supplies the woman's face, hair and wardrobe only; @{bob/default#image} supplies the man's face, hair and wardrobe only; @{shot01#last} supplies only the opening pose, spacing and arm contacts. Her arms are around his waist and his arms are across her shoulders. 0.0–1.2 s they hold the embrace; 1.2–2.4 s their arms loosen and withdraw; 2.4–4.0 s they step apart. Medium two-shot at eye level, fixed camera, overcast daylight from frame left.</prompt>
</video-gen>
```

**Quality and duration**:

- For multi-segment chaining, prefer the higher-quality tier exposed by the active schema over a low-step variant, to reduce appearance drift between segments.
- When fewer splices matter more than model-specific features and the active schema allows a longer per-generation clip, a longer cap can turn a two-seam sequence into one generation; verify the actual cap rather than assuming a number.
- Check the active model's schema and capability strip in the Inspector before wiring: they list allowed roles, duration and other limits, quality tiers, and mutual-exclusion rules. When the UI or documentation supplies a different limit, use the current one.

## 3. Three Action-Agnostic Chaining Topologies

Use these minimal skeletons only as topology references; follow [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md) for complete syntax. All XML blocks in this section are source examples; compiled model-facing prompt text is shown in `video-prompting`, never copied back into source.

### Topology A — Seamless One-Take (`first-frame` Clean Handover Frame)

- Do not blindly chain `#last`: tail frames often carry motion blur, blinking, occlusion, or identity drift. When the previous clip exists, inspect actual sampled frames with the `video-analysis` skill (adaptive `#at=` percentages, then closer samples around the motion boundary) and choose the sharpest, clearest face-visible frame (`shot01#t=...`, `shot01#f=...`, `shot01#at=...`, or a named marker `shot01/handover`). Request `#last` before judging the tail; use it only when the actual tail evidence is crisp, never claim it is blurred without requesting it, and remember that sparse samples do not prove smoothness.
- If the chosen handover frame is earlier than the previous clip's final frame, either trim the outgoing clip at that handover point or state the intentional overlap so the next segment does not jump backward in time. Record which choice applies and note any uncertainty from unverified final frames.
- When the character's face is visible in the handover frame and the node actually binds that frame as `first-frame` under a schema that supports it, `first-frame` alone is the strongest identity lock. Viewing the frame, linking `sequence`, or writing prose does not send it to generation. Keep `<inputs>` to `first-frame` only and spend `<prompt>` on continuing motion, camera, lighting and sound.
- In an FL2V source prompt, use prose visual-role wording such as `the woman in the grey wool coat` (or a description-only `@{linxiao/default#desc}` when its description is the anchor you want) instead of a bare `@{linxiao/default}`: a bare entity reference binds the primary image and can violate exclusive role groups or add a competing reference. Keep character names only inside quoted spoken dialogue. Apply the same rule to the Topology B video prompt.

```xml
<video-gen id="shot02" name="Shot 02 continuation">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="first-frame" target="shot01#t=4.2s" />
  </inputs>
  <prompt>The woman in the grey wool coat lowers the letter to the cafe table with her right hand, then looks toward the window; medium shot at eye level, about 29° diagonal field of view, fixed camera, overcast daylight from frame left, rain on the window.</prompt>
</video-gen>
```

Use the Inspector Inputs panel (or the canvas video wire picker) to switch `#last` to a specific time, frame or ratio without editing the action prompt. The target grammar remains unbraced and is owned by the protocol.

### Topology B — Multi-Generation Anti-Drift / Back-to-Front Turn / New Character Entry (Image-Gen Re-Anchor Bridge)

- After several generations, or at a back-to-front turn or new-character entrance, re-anchor identity before the next video segment.
- Insert an `<image-gen>` bridge node that combines the upstream handover frame (`@{shot01#...}`) with the canonical entity portrait (`@{linxiao/default#image}`). The bridge is asked to keep the handover framing, lighting, and pose while restoring canonical face, hairstyle, and costume details, or compositing an entering character into the scene. Inspect the generated bridge image with `view_reference` before using it; the result is not guaranteed to preserve every pixel or framing detail, so repair only the failed dimension under the normal retry and compute-approval rules.
- Feed the bridge image into the next `<video-gen>` as `first-frame` (FL2V). Do not put both the bridge image and reference-media roles into the same node when the schema forbids mixing; check the active schema and capability strip first.

```xml
<image-gen id="shot02-anchor" name="Shot 02 re-anchor frame">
  <params provider="studio" model="image-preview" />
  <prompt>Keep the exact framing, lighting and pose of @{shot01#t=4.2s}; restore the canonical face and costume of @{linxiao/default#image}.</prompt>
</image-gen>

<video-gen id="shot02" name="Shot 02">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="first-frame" target="shot02-anchor" />
  </inputs>
  <prompt>The woman in the grey wool coat turns from the window toward the doorway; medium close-up at eye level, about 29° diagonal field of view, fixed camera, overcast daylight from frame left.</prompt>
</video-gen>
```

### Topology C — Angle Cut / Reverse Shot / Voice & Audio Continuity (`sequence` + R2V)

- When a hard cut, push-in, over-the-shoulder angle or occlusion hides the splice, or when voice timbre/audio continuity matters more than a locked opening frame, do not force FL2V.
- Link `role="sequence"` to keep storyboard/canvas ordering without passing pixels or creating a media dependency. A `sequence` link emits zero media slots, does not pollute the prompt, does not conflict with model role rules, and does not block running the downstream node before the upstream exists. It projects as a dashed secondary canvas edge and participates in left-to-right canvas arrangement and film assembly ordering.
- Pair canonical entity references in `<prompt>` (and/or `reference-video` or `audio-reference` in `<inputs>`) with the new shot wording. Use R2V roles only, never alongside `first-frame` / `last-frame` on a model whose schema forbids mixing. The inline `@{linxiao/default}` below supplies the R2V reference, while the `sequence` link passes no media slot, so no exclusive-role group is mixed.

```xml
<video-gen id="shot03" name="Reverse shot">
  <params provider="studio" model="video-preview" duration="6" />
  <inputs>
    <ref role="sequence" target="shot02" />
  </inputs>
  <prompt>Reverse angle from the cafe aisle: @{linxiao/default} sits at the table facing frame right and lifts the cup; medium shot at eye level, about 29° diagonal field of view, overcast daylight from frame left, quiet cafe room tone.</prompt>
</video-gen>
```

## 4. Pre-Delivery Chaining Self-Check

Before handing off a long-video chain, verify each item and state its basis:

- Handover frame sharpness and face visibility are verified from actual sampled frames or the inspected bridge image (not a blurred, near-black, or drifting tail); `#last` is requested before any blur claim and used only when the actual tail is crisp; sparse samples are not treated as proof of smooth motion.
- Zero `first-frame` / `last-frame` + `reference-image` / `reference-video` / `audio-reference` conflicts on any node whose schema forbids mixing; the active role schema, limits, and quality tier were checked, and each example's prompt references do not add conflicting media bindings (prose visual-role wording and `#desc` are text-only while a frame role is bound).
- An earlier handover frame than the outgoing clip's end is matched by trimming the outgoing clip at that point or by a stated intentional overlap, with no temporal jump.
- Wiring is decoupled from action copy: changing frame/role/model does not require rewriting the performance or camera wording.
- Every segment is a sealed file: lighting direction, lens/focal lock, geography and spatial constants are restated in each segment's `<prompt>` per `video-prompting`; no "same as above" or "continue from previous clip" text.
- A `sequence` link is used only for ordering, never expected to pass a frame; FL2V uses a clean handover frame or approved image-gen re-anchor bridge; R2V is only used where a cut/occlusion or semantic conditioning hides the seam.
- Actual opened image and sampled previous ending (the last clearly inspected state, not assumed true end) were used for the next pose; any actual-versus-intent conflict is recorded per narrative-continuity, and character/face/costume continuity is anchored to canonical entity references at any re-anchor bridge or R2V cut.
- No extra retry or repair was generated without explicit compute authorization.
