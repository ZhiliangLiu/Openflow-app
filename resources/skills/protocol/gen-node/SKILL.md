---
name: protocol/gen-node
description: 'Openflow V2 generation node XML schema under nodes/*.xml: text-gen, image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.'
metadata:
  version: "2.0.0"
  displayName: Generation node XML protocol
  author: Openflow
---

# Generation Node XML Protocol (`nodes/*.xml`)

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
     - Valid `role` values: `first-frame`, `last-frame`, `reference-image`, `style-reference`, `inpaint-mask`, `control-depth`, `control-pose`, `reference-video`, `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio`, `system-context`, `attachment`.
     - `target` uses semantic address syntax without `@{}` wrappers (e.g. `shot01#first`, `linxiao/default`, `media:imports/a.mp4#first`).
  4. Required `<prompt>...</prompt>`. Escape `&` as `&amp;` and `<` as `&lt;`.
  5. Optional `<markers>` — valid only on `<video-gen>` and `<audio-gen>`.
     - Point marker: `<marker id="<id>" name="<label>" t="3800ms" />` (`ms` or `s`).
     - Range marker: `<marker id="<id>" name="<label>" start="500ms" end="2000ms" />` (`start` and `end` must be paired).
- `<inputs>` binds explicit model slots; `<prompt>` holds text and inline `@{...}` references.

## Minimal Valid Examples

```xml
<image-gen id="shot01-keyframe" name="Shot 01 Keyframe">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <inputs>
    <ref role="reference-image" target="linxiao/default" />
  </inputs>
  <prompt>@{linxiao} standing under rain outside the inn.</prompt>
</image-gen>
```

```xml
<video-gen id="shot02" name="Turn Around">
  <alias>Turn</alias>
  <params aspect-ratio="16:9" duration="5" fps="24" model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="shot01-keyframe#output" />
  </inputs>
  <prompt>Follow @{script/s02}; @{linxiao/elder} turns slowly &amp; looks back.</prompt>
  <markers>
    <marker id="turn-end" name="Turn hold" t="3800ms" />
    <marker id="turn-clip" name="Turn span" start="500ms" end="2000ms" />
  </markers>
</video-gen>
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
- Writing unescaped `&` or `<` inside `<prompt>`.
