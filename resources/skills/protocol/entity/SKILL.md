---
name: protocol/entity
description: 'Openflow V3 entity XML schema in the global Library under entities/**/*.xml: kinds, variants, media bindings, aliases, and validation rules.'
metadata:
  version: "3.0.0"
  displayName: Entity XML protocol
  author: Openflow
---

# Entity XML Protocol (`entities/**/*.xml`)

Entities are global Library objects visible from every canvas. Use them for characters, locations, props, styles, voices, and other recurring concepts; variants hold state changes and media bindings.

## Schema

- Root: `<entity id="<symbol-id>" kind="<kind>" name="<display-name>">`. `kind` is one of `character`, `location`, `prop`, `style`, `voice`, `other`.
- Optional root children before variants: repeatable `<alias>...</alias>` (unique per entity, bounded count); one `<summary>...</summary>`; one `<voice provider="<id>" voice-id="<id>" ... />` used for TTS/speaker bindings (`provider` and `voice-id` required; optional `speech-rate` 0.5–2.0, `pitch-semitones` -12–12, `reference-audio`, `emotion-default`).
- Variants: at least one `<variant id="<variant-id>" name="<variant-name>">`; exactly one has `id="default"`. Each variant requires exactly one `<desc>...</desc>`, optional `<alias>` elements, optional `<anchor lang="...">` elements, and any number of `<media ... />` elements, in the order alias, desc, anchor, media.
- Anchor: `<anchor lang="en">...</anchor>` is a short English visual description of the variant in plain text, without the character's name. `lang` is required and unique within the variant; the compiler reads only `en`. Video models that take an English prompt body (MiniMax H3/Hailuo, Gemini Omni/Veo) expand a bare `@{...}` reference to this text instead of `<desc>`, so a Chinese `<desc>` does not end up in an English prompt. Write it in English even when the prompts use another language. Keep it in step with `<desc>` when the look changes. See `protocol/mentions` for `#anchor`.
- Media: `<media id="<media-id>" src="<project-relative-path>" name="<optional-label>" />`, or a non-self-closing `<media>` containing `<alias>` children. `src` must start with `media/imports/` or `media/outputs/`; parent traversal (`../`), absolute paths, backslashes, and unsupported path characters are forbidden.
- The first `<media>` is the variant's primary media; when audio is needed, the first audio media is used. Saving a generated result into an entity (Save to entity or Save as new variant) copies it into `media/imports/` as an independent file; never point an entity binding at a node's un-adopted output, because un-adopted outputs can be overwritten or discarded on rerun or deletion.
- Voice entities bind audio media; image generation is disabled for `voice` entities.
- Aliases are at most 8 per object, each 1–64 Unicode scalars without control characters; duplicate aliases on one object are rejected.
- XML rejects DTDs, namespaces, processing instructions, and nested markup inside `<desc>`, `<anchor>` or `<summary>`. Escape `&` as `&amp;` and `<` as `&lt;`.

## Minimal valid example

```xml
<entity id="linxiao" kind="character" name="Lin Xiao">
  <alias>Xiao</alias>
  <summary>Protagonist with a faint scar near the left brow.</summary>
  <variant id="default" name="Young">
    <desc>Short dark hair, weathered indigo robe.</desc>
    <anchor lang="en">a young man with short dark hair and a weathered indigo robe</anchor>
    <media id="front" src="media/imports/linxiao_front.png" name="Front portrait" />
  </variant>
  <variant id="elder" name="Elder">
    <desc>Silver hair and beard, dark wool coat.</desc>
  </variant>
</entity>
```

## Common errors

- Missing `<variant id="default">`, two defaults, or using `default="true"` instead of `id="default"`.
- Missing `<desc>` inside a variant, or duplicate `<summary>` elements.
- `<anchor>` without `lang`, or two anchors with the same `lang` in one variant.
- Using `../`, absolute paths, or a directory outside `media/imports/` and `media/outputs/` in `src`.
- Creating image generation nodes for a `voice` entity instead of audio nodes.
