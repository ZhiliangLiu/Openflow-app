---
name: protocol/gen-node
description: 'Openflow V3 generation node XML schema for canvases/<canvas>/nodes/<id>.xml and Inspector scratch nodes: text-gen, image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.'
metadata:
  version: "3.0.0"
  displayName: Generation node XML protocol
  author: Openflow
---

# Generation Node XML Protocol (`canvases/<canvas>/nodes/<id>.xml`)

One XML file is one generation node and one canvas card. Canvas nodes live under `canvases/<canvas>/nodes/<id>.xml` and are scoped to that canvas; Inspector scratch nodes use the same format under `.openflow/scratch/<session>/` and are owned by the app — agents must not write there. Node IDs are unique within their scope; the same ID may exist in different canvases. Reference syntax, selectors, and scope rules are owned by [protocol/mentions](../mentions/SKILL.md).

## Schema

- Root elements: `<text-gen>`, `<image-gen>`, `<video-gen>`, or `<audio-gen>`.
- Required root attributes: `id` and `name`. Optional root attribute: `locked` (`true` or `false`).
- Children in canonical order:
  1. Optional `<alias>...</alias>` elements (repeatable).
  2. Required `<params ... />`:
     - `provider` and `model` are either both written on the node or both omitted to inherit the manifest's model defaults for the node type.
     - Attribute names are lowercase-hyphenated. Common creative overrides are `aspect-ratio`, `resolution`, `fps`, and `language`; the model schema declares the remaining keys, ranges, enums, and defaults.
     - Audio nodes require `mode` (`tts`, `music`, or `sfx`). Text nodes accept booleans `vision` and `doc-glossary` (default false).
     - Unknown keys, invalid combinations, and models without a schema block generation.
  3. Optional `<inputs>` containing `<ref role="<role>" target="<address>" />`.
     - Roles: `first-frame`, `last-frame`, `reference-image`, `style-reference`, `inpaint-mask`, `control-depth`, `control-pose`, `reference-video`, `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio`, `system-context`, `attachment`, and `sequence`.
     - `target` is a semantic address without `@{...}`, for example `shot01#last`, `linxiao/default`, or `media:imports/a.mp4#first`. It resolves in the node's canvas scope (same-canvas nodes first, then Global).
     - `<inputs>` is for structured slots. `sequence` is ordering only: it passes no media slot or prompt text, creates no execution dependency, conflicts with no model role rule, and drives storyboard/canvas order. Narrative references stay inline in `<prompt>` instead of being duplicated in `<inputs>`.
     - Models with mutually exclusive role groups (for example MiniMax H3 with separate first/last-frame and reference modes, Seedance 2.5, Google Gemini Omni 1.2) reject `first-frame`/`last-frame` combined with `reference-image`/`reference-video`/`audio-reference` on the same node.
  4. Required `<prompt>...</prompt>` with semantic `@{...}` references only; never hand-write model-native markers. Escape `&` as `&amp;` and `<` as `&lt;`. The one literal-text exception is the local title-card model: with `<params provider="openflow-local" model="title-card" />`, `<prompt>` is the exact on-screen text and must not contain `@{...}` references.
  5. Optional `<markers>` on `<video-gen>` and `<audio-gen>` only.
     - Point marker: `<marker id="<id>" name="<label>" t="3800ms" />`.
     - Interval marker: `<marker id="<id>" name="<label>" start="500ms" end="2000ms" />`; `start` and `end` are paired and `start < end`.
- XML rejects DTDs, namespaces, processing instructions, unknown elements or attributes, duplicate single-value elements, and nested markup in text. Standard entities, numeric escapes, and comments are allowed.

## Prompt references

Write references only as semantic `@{...}`. The compiler expands them and renders model-native markers automatically; see [protocol/mentions](../mentions/SKILL.md) for addresses and selectors. Image, video, and audio generation prompts never reference documents or document sections; write the needed script or storyboard content directly in `<prompt>`. Document references belong in text generation nodes only, where `@{<doc-id>}` or `@{<doc-id>/<anchor>}` expands the document or section body. A referenced upstream node needs no adopted output yet: the dependency is projected automatically, cascade runs execute upstream layers first, and preview shows pending upstream slots. A single-node run with a pending upstream reference stops with `upstream_output_pending`.

Saving a generated result back to an entity is always an explicit user action (Save to entity); never add a delivery element or entity-writeback edge to a node.

## Examples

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
  <prompt>@{linxiao/elder} turns slowly &amp; looks back.</prompt>
  <markers>
    <marker id="turn-end" name="Turn hold" t="3800ms" />
    <marker id="turn-clip" name="Turn span" start="500ms" end="2000ms" />
  </markers>
</video-gen>
```

```xml
<video-gen id="title-card-01" name="Title card">
  <params provider="openflow-local" model="title-card" duration="4" layout="center" />
  <inputs>
    <ref role="first-frame" target="shot01#last" />
  </inputs>
  <prompt>Twenty years earlier</prompt>
</video-gen>
```

Local title cards (`openflow-local` / `title-card`) are always available free of charge, use literal `<prompt>` text with no `@{...}` references (the prompt may be empty to draw no text), and accept at most one `first-frame` background image. Their parameter keys keep underscores (`font_size`, `text_color`, `text_style`, `background_color`, `fade_in`, `fade_out`, `text_fade`); `ratio` defaults to the canvas aspect ratio when unset. See [video-prompting · Local title cards](../../video-prompting/SKILL.md#local-title-cards) for all parameter keys, defaults, and examples.

For reference-sheet nodes, use `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}`) in `<prompt>` instead of copying description text. For multi-segment chaining, per-clip opening-role decisions, clean handover frames, image re-anchoring, and `sequence` versus `first-frame` topologies, read [long-video-chaining](../../long-video-chaining/SKILL.md): a previous tail frame is `reference-image` by default and becomes `first-frame` only under its continuous-take, face-inventory and frame-quality conditions, while a composed verified opening still is the normal `first-frame`.

## Common errors

- Omitting `<params />` or `<prompt>`, or writing one of `provider`/`model` without the other.
- Adding `<markers>` to a text or image node, or writing unpaired `start`/`end`.
- Hand-writing model-native markers in `<prompt>` instead of semantic `@{...}` references.
- Duplicating an inline narrative reference in `<inputs>`, or appending `#output` to an inline narrative reference.
- Mixing `first-frame`/`last-frame` with `reference-image`/`reference-video`/`audio-reference` on a model with exclusive role groups.
- Referencing a node from another canvas; promote its output into an entity variant and reference the entity instead.
