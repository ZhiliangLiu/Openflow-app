---
name: protocol/gen-node
description: 'Openflow V3 generation node XML schema for canvases/<canvas>/nodes/<id>.xml and Inspector scratch nodes: image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.'
metadata:
  version: "3.0.0"
  displayName: Generation node XML protocol
  author: Openflow
---

# Generation Node XML Protocol (`canvases/<canvas>/nodes/<id>.xml`)

One XML file is one generation node and one canvas card. Canvas nodes live under `canvases/<canvas>/nodes/<id>.xml` and are scoped to that canvas; Inspector scratch nodes use the same format under `.openflow/scratch/<session>/` and are owned by the app, so agents must not write there. Node IDs are unique within their scope; the same ID may exist in different canvases. Reference syntax, selectors, and scope rules are owned by `protocol/mentions`.

## Schema

- Root elements: `<image-gen>`, `<video-gen>`, or `<audio-gen>`.
- Required root attributes: `id` and `name`. Optional root attribute: `locked` (`true` or `false`).
- Children in canonical order:
  1. Optional `<alias>...</alias>` elements (repeatable).
  2. Required `<params ... />`:
     - Write both `provider` and `model` on the node or omit both to inherit the manifest's model defaults for the node type.
     - Use lowercase ASCII attribute names as the model schema declares them; hyphens and underscores are both allowed (for example `aspect-ratio`, `image_size`). Common creative overrides are `aspect-ratio`, `resolution`, `fps`, and `language`; the model schema declares the remaining keys, ranges, enums, and defaults.
     - Audio nodes require `mode` (`tts`, `music`, or `sfx`).
     - Unknown keys, invalid combinations, and models without a schema block generation.
  3. Optional `<inputs>` containing `<ref role="<role>" target="<address>" />`.
     - Roles: `first-frame`, `last-frame`, `reference-image`, `style-reference`, `inpaint-mask`, `control-depth`, `control-pose`, `reference-video`, `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio`, `attachment`, and `sequence`.
     - `target` is a semantic address without `@{...}`, for example `shot01#last`, `linxiao/default`, or `media:imports/a.mp4#first`. It resolves in the node's canvas scope (same-canvas nodes first, then Global).
     - `<inputs>` is for structured slots. `sequence` is ordering only: it passes no media slot or prompt text, creates no execution dependency, conflicts with no model role rule, and drives storyboard/canvas order. Keep narrative references inline in `<prompt>` instead of duplicating them in `<inputs>`.
     - Some models reject combining `first-frame`/`last-frame` with `reference-image`/`reference-video`/`audio-reference` on the same node; role exclusivity is declared by the active model schema and Inspector capability strip.
  4. Required `<prompt>...</prompt>` with semantic `@{...}` references only; never hand-write model-native markers, except a literal tag that the model's format file tells you to type (for example MiniMax H3's frame line). Escape `&` as `&amp;` and `<` as `&lt;`. The one literal-text exception is the local title-card model: with `<params provider="openflow-local" model="title-card" />`, `<prompt>` is the exact on-screen text and must not contain `@{...}` references.
     - On every new `<video-gen>` except a title card, write `<prompt checks="1">`: a prompt that breaks the format its model declares then blocks generation instead of only warning. Do not add it to an existing node unless you rewrite the whole prompt.
     - Write one prompt per node. The Inspector switch that translates video prompts to English before sending is an app-wide choice; it applies to prompts with `checks="1"`, works on the text being sent and saves nothing in this file, so there is no attribute or element for a translation. `video-prompting` chooses the language of the prose.
     - `keep-language-for="<provider>/<model>"` records the user's own choice in the Inspector to send non-English text untranslated. Keep it when you edit the file; never add it yourself.
  5. Optional `<markers>` on `<video-gen>` and `<audio-gen>` only.
     - Point marker: `<marker id="<id>" name="<label>" t="3800ms" />`.
     - Interval marker: `<marker id="<id>" name="<label>" start="500ms" end="2000ms" />`; `start` and `end` are paired and `start < end`.
- XML rejects DTDs, namespaces, processing instructions, unknown elements or attributes, duplicate single-value elements, and nested markup in text. Standard entities, numeric escapes, and comments are allowed.

## Prompt references

Write references only as semantic `@{...}`. The compiler expands them and renders model-native markers automatically; see `protocol/mentions` for addresses and selectors. Generation prompts never reference documents or document sections; write the needed script or storyboard content directly in `<prompt>`.

A referenced upstream node needs no adopted output yet: the dependency is projected automatically, cascade runs execute upstream layers first, and preview shows pending upstream slots. A single-node run with a pending upstream reference stops with `upstream_output_pending`.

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
  <prompt checks="1">@{linxiao/elder} turns slowly &amp; looks back.</prompt>
  <markers>
    <marker id="turn-end" name="Turn hold" t="3800ms" />
    <marker id="turn-clip" name="Turn span" start="500ms" end="2000ms" />
  </markers>
</video-gen>
```

For title-card parameters and examples, see `video-prompting` reference `references/title-card.md`.

For reference-sheet nodes, use `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}`) in `<prompt>` instead of copying description text. For multi-segment chaining and the per-clip `first-frame` versus `reference-image` decision, read `long-video-chaining`.

## Common errors

- Omitting `<params />` or `<prompt>`, or writing one of `provider`/`model` without the other.
- Adding `<markers>` to a text or image node, or writing unpaired `start`/`end`.
- Hand-writing model-native markers in `<prompt>` instead of semantic `@{...}` references.
- Duplicating an inline narrative reference in `<inputs>`, or appending `#output` to an inline narrative reference.
- Mixing `first-frame`/`last-frame` with `reference-image`/`reference-video`/`audio-reference` on a model with exclusive role groups.
- Referencing a node from another canvas; promote its output into an entity variant and reference the entity instead.
