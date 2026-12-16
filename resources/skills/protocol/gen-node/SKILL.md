---
name: protocol/gen-node
description: 'Openflow V3 generation node XML schema under canvases/<canvas>/nodes/*.xml and .openflow/scratch/<session>/nodes/*.xml: text-gen, image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.'
metadata:
  version: "2.0.0"
  displayName: Generation node XML protocol
  author: Openflow
---

# Generation Node XML Protocol (`canvases/<canvas>/nodes/*.xml`)

## Schema

- Root elements: `<text-gen>`, `<image-gen>`, `<video-gen>`, `<audio-gen>`.
- Required root attributes: `id="<symbol-id>"`, `name="<display-name>"`.
- Optional root attribute: `locked="true"` (or `"false"`).
- Children in canonical order:
  1. Optional `<alias>...</alias>` (repeatable).
  2. Required `<params ... />`.
     - `provider` and `model` must be paired if either is present.
     - Common attributes: `aspect-ratio`, `resolution`, `duration`, `fps`, `language`, `mode` (required on `<audio-gen>`: `tts`, `music`, or `sfx`), `vision` and `doc-glossary` (text).
  3. Optional `<inputs>` containing `<ref role="<role>" target="<target>" />`.
     - Reserve `<inputs>` for structural or narrative-ordering links: `first-frame`, `last-frame`, `reference-image`, `control-pose`, `inpaint-mask`, `control-depth`, `style-reference`, `background-audio`, `lip-sync-audio`, `voice-reference`, `audio-reference`, `system-context`, `attachment`, `reference-video`, and `sequence`.
     - Valid `role` values: `first-frame`, `last-frame`, `reference-image`, `style-reference`, `inpaint-mask`, `control-depth`, `control-pose`, `reference-video`, `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio`, `system-context`, `attachment`, `sequence`.
     - `sequence` is an ordering/storyboard link only: it emits zero media slots, adds no prompt text, creates no execution dependency (the downstream node can run before the upstream has an output), creates no mutual-exclusion conflict, projects onto the canvas as a dashed secondary edge, and participates in left-to-right canvas arrangement and rough-cut ordering.
     - `target` uses semantic address syntax without `@{}` wrappers (e.g. `shot01#first`, `shot01#last`, `shot01#t=4.2s`, `shot01#f=24`, `shot01#at=50%`, `linxiao/default`, `media:imports/a.mp4#first`). See [protocol/mentions](../mentions/SKILL.md) for the full selector syntax (including `#t=2500ms` / `#t=2.5s`, `#f=24`, `#at=50%`).
     - Video frame handover wires use a target selector: `target="shot01#last"` takes the previous last frame, `target="shot01#first"` the previous first frame, `target="shot01#t=..."`, `#f=...`, or `#at=...` selects a specific frame. `role="first-frame"` locks frame 0 (FL2V); `role="reference-video"` and `role="reference-image"` are semantic R2V conditioning and drift on frame 0.
     - Mutual exclusion: on models with exclusive role groups (for example MiniMax H3 with separate `fl2va`/`ref2va` weights, Seedance 2.5, and Google Gemini Omni 1.2), never bind `first-frame` / `last-frame` together with `reference-image` / `reference-video` / `audio-reference` on the same node.
     - For multi-segment long takes, clean handover frame selection, image-gen re-anchoring, and `sequence` vs `first-frame` topologies, read [long-video-chaining](../../long-video-chaining/SKILL.md).
  4. Required `<prompt>...</prompt>`. Escape `&` as `&amp;` and `<` as `&lt;`.
  5. Optional `<markers>` — valid only on `<video-gen>` and `<audio-gen>`.
     - Point marker: `<marker id="<id>" name="<label>" t="3800ms" />` (`ms` or `s`).
     - Range marker: `<marker id="<id>" name="<label>" start="500ms" end="2000ms" />` (`start` and `end` must be paired).
- `<inputs>` binds explicit structural slots; `<prompt>` holds story text and inline `@{...}` references.

## Prompt References and Model-Native Markers

For chaining strategy over 15s or across multiple clips, read [long-video-chaining](../../long-video-chaining/SKILL.md).

1. Never hand-write model-native markers such as `{{ref 1}}` or `Image 1` (or localized variants of them) inside `<prompt>`. Always write semantic references: `@{node-id}`, `@{entity-id}`, or `@{entity/variant}`.
2. The compiler renders model-native reference markers automatically and numbers them 1-based in attachment order: `Image N` for image models and `{{ref N}}` for video models. Audio references are attached without a text marker.
3. When an upstream image, video, or audio generation node or an entity is part of the narrative, write its reference inline in `<prompt>`, for example `Same face as @{su-bai-village}, now older with white hair`. Do not duplicate that narrative reference in `<inputs>` and do not add `#output` to inline prompt references.
4. Entity references keep their name and description followed by the reference marker when a visual slot binds, for example `@{linxiao}` compiles to `Lin Xiao: ... Image 1` for an image model.
5. A referenced upstream generation node does not need an adopted output yet. Openflow creates the dependency edge automatically, cascade runs execute upstream layers first, and Preview Compilation shows pending upstream slots with a warning instead of failing compilation. A single-node generation run that still has a pending upstream reference stops with `upstream_output_pending` instead of generating without the reference.

## Minimal Valid Examples

```xml
<image-gen id="shot01-keyframe" name="Shot 01 Keyframe">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <inputs>
    <ref role="style-reference" target="ink/default" />
  </inputs>
  <prompt>@{linxiao} standing under rain outside the inn.</prompt>
</image-gen>
```

```xml
<video-gen id="shot02" name="Turn Around">
  <alias>Turn</alias>
  <params aspect-ratio="16:9" duration="5" fps="24" model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="shot01-keyframe" />
  </inputs>
  <prompt>Follow @{script/s02}; @{linxiao/elder} turns slowly &amp; looks back.</prompt>
  <markers>
    <marker id="turn-end" name="Turn hold" t="3800ms" />
    <marker id="turn-clip" name="Turn span" start="500ms" end="2000ms" />
  </markers>
</video-gen>
```

```xml
<video-gen id="shot02" name="Shot 02">
  <params provider="studio" model="video-preview" duration="8" />
  <inputs>
    <ref role="sequence" target="shot01" />
  </inputs>
  <prompt>@{linxiao/default} continues the same scene.</prompt>
</video-gen>
```

```xml
<image-gen id="su-bai-older" name="Su Bai Older Portrait">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <prompt>Same face as @{su-bai-village}, now older with white hair.</prompt>
</image-gen>
```

### Entity Reference Image Node (Reusing `#desc`)

```xml
<image-gen id="linxiao-elder-lookdev" name="Lin Xiao Elder Lookdev">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <inputs>
    <ref role="reference-image" target="linxiao/default#image" />
  </inputs>
  <prompt>@{linxiao/elder#desc}, studio neutral turnaround sheet.</prompt>
</image-gen>
```

- Do not add `<delivery>` elements or reverse entity-writeback edges to generation nodes. Saving a generated image back to an entity is always an explicit user action, never a node XML field.

## Common Errors

- Omitting `<params />` or `<prompt>`.
- Setting `provider` without `model` (or vice versa).
- Adding `<markers>` to `<text-gen>` or `<image-gen>`.
- Hand-writing model-native markers such as `{{ref 1}}` or `Image 1` (or localized variants of them) in `<prompt>` instead of semantic `@{...}` references.
- Duplicating a narrative prompt reference in `<inputs>` or appending `#output` to it.
- Writing unescaped `&` or `<` inside `<prompt>`.
- Mixing `first-frame`/`last-frame` with `reference-image`/`reference-video`/`audio-reference` on a model that declares those role groups mutually exclusive.
- Passing `#last` as `reference-image` and expecting a pixel-locked first frame.
