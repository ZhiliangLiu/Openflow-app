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
| **FL2V (First/Last-frame to Video)** | `first-frame`, optional `last-frame` | Locks frame 0 pixel-exact to the supplied frame. A crisp upstream tail frame produces a seamless one-take seam. | Default for continuous one-take chaining and exact handover seams. |
| **R2V (Reference to Video)** | `reference-image`, `reference-video`, `audio-reference` | Semantic/appearance conditioning only. Frame 0 is regenerated and drifts 5–20% from the reference; hard-splicing after `#last` creates a visible jump cut. | Angle cuts, reverse shots, action transfer, voice/audio continuity, or when the seam is hidden by a cut/occlusion. |

**Strict mutual exclusion**: MiniMax H3 ships separate 20.9 GB `fl2va` and `ref2va` diffusion weights (both Colab and Cloud), and Seedance 2.5 and Google Gemini Omni 1.2 enforce the same rule. On those models NEVER bind `first-frame` / `last-frame` together with `reference-image` / `reference-video` / `audio-reference` on the same `<video-gen>` node. Pick one mode for that node; use a bridge `<image-gen>` node or a separate segment when you need both continuity and reference conditioning.

**Anti-pattern**: feeding `shot01#last` as a plain `reference-image` while writing "this is your first frame" and expecting a zero-jump seamless one-take. That is R2V conditioning, not a locked first frame; frame 0 will drift.

**Quality and duration**:

- For multi-segment chaining prefer a 20-step quality tier (for example `MiniMax-H3`, not low-step Turbo/Lite variants) to reduce appearance drift between segments.
- When fewer splices matter more than model-specific features, Seedance 2.5 supports up to 30 seconds per clip, which can turn a two-seam sequence into one generation.
- Check the active model's capability strip in the Inspector before wiring: it lists allowed roles, limits and mutual-exclusion rules.

## 3. Three Action-Agnostic Chaining Topologies

Use these minimal skeletons only as topology references; follow [protocol/gen-node](../protocol/gen-node/SKILL.md) and [protocol/mentions](../protocol/mentions/SKILL.md) for complete syntax.

### Topology A — Seamless One-Take (`first-frame` Clean Handover Frame)

- Do not blindly chain `#last`: the final ~0.5 s often has motion blur, blinking, occlusion or drift. Inspect candidate handover frames and choose the sharpest, clearest face-visible frame (`shot01#t=...`, `shot01#f=...`, `shot01#at=...`, or a named marker `shot01/handover`). Use `#last` only when the tail is crisp.
- When the character's face is visible in the handover frame, `first-frame` alone is the strongest identity lock. Keep `<inputs>` to `first-frame` only and spend `<prompt>` on continuing motion, camera, lighting and sound.

```xml
<video-gen id="shot02" name="Shot 02 continuation">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="first-frame" target="shot01#t=4.2s" />
  </inputs>
  <prompt>@{linxiao/default} continues the same action, lens and lighting from the handover frame.</prompt>
</video-gen>
```

Use the Inspector Inputs panel (or the canvas video wire picker) to switch `#last` to a specific time, frame or ratio without editing the action prompt.

### Topology B — Multi-Generation Anti-Drift / Back-to-Front Turn / New Character Entry (Image-Gen Re-Anchor Bridge)

- After several generations, or at a back-to-front turn or new-character entrance, re-anchor identity before the next video segment.
- Insert an `<image-gen>` bridge node that combines the upstream handover frame (`@{shot01#...}`) with the canonical entity portrait (`@{linxiao/default#image}`). The bridge preserves 100% of framing, lighting and pose from the handover frame while restoring canonical face, hairstyle and costume details, or composites an entering character into the scene.
- Feed the bridge image into the next `<video-gen>` as `first-frame` (FL2V). Do not put both the bridge image and reference-media roles into the same mutually exclusive node.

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
  <prompt>@{linxiao/default} continues the action from the re-anchored first frame.</prompt>
</video-gen>
```

### Topology C — Angle Cut / Reverse Shot / Voice & Audio Continuity (`sequence` + R2V)

- When a hard cut, push-in, over-the-shoulder angle or occlusion hides the splice, or when voice timbre/audio continuity matters more than pixel-locked frame 0, do not force FL2V.
- Link `role="sequence"` to keep storyboard/canvas ordering without passing pixels or creating a media dependency. A `sequence` link emits zero media slots, does not pollute the prompt, does not conflict with model role rules, and does not block running the downstream node before the upstream exists. It projects as a dashed secondary canvas edge and participates in left-to-right canvas arrangement and film assembly ordering.
- Pair canonical entity references in `<prompt>` (and/or `reference-video` or `audio-reference` in `<inputs>`) with the new shot wording. Use R2V roles only, never alongside `first-frame` / `last-frame` on a mutually exclusive model.

```xml
<video-gen id="shot03" name="Reverse shot">
  <params provider="studio" model="video-preview" duration="6" />
  <inputs>
    <ref role="sequence" target="shot02" />
  </inputs>
  <prompt>Reverse angle on @{linxiao/default} in the same room, matching the established lighting and geography.</prompt>
</video-gen>
```

## 4. Pre-Delivery Chaining Self-Check

Before handing off a long-video chain, verify each item and state its basis:

- Handover frame sharpness is verified (not a blurred/near-black tail, eyes open and face visible); `#last` is used only when the actual tail is crisp.
- Zero `first-frame` / `last-frame` + `reference-image` / `reference-video` / `audio-reference` conflicts on any mutually exclusive model node.
- Wiring is decoupled from action copy: changing frame/role/model does not require rewriting the performance or camera wording.
- Every segment is a sealed file: lighting direction, lens/focal lock, geography and spatial constants are restated in each segment's `<prompt>` per `video-prompting`; no "same as above" or "continue from previous clip" text.
- A `sequence` link is used only for ordering, never expected to pass a frame; FL2V uses a clean handover frame or image-gen re-anchor bridge; R2V is only used where a cut/occlusion or semantic conditioning hides the seam.
- Character/face/costume continuity is anchored to canonical entity references at any re-anchor bridge or R2V cut.
