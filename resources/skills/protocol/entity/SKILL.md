---
name: protocol/entity
description: 'Openflow V3 entity XML schema in the global Library under entities/**/*.xml: kinds, variants, media bindings, aliases, and validation rules.'
metadata:
  version: "3.0.0"
  displayName: Entity XML protocol
  author: Openflow
---

# Entity XML Protocol (`entities/**/*.xml`)

Entities are global Library objects, visible from every canvas. Use them for characters, locations, props, styles, voices, and other recurring concepts; variants hold state changes and media bindings.

## Schema

- Root: `<entity id="<symbol-id>" kind="<kind>" name="<display-name>">`.
- `kind`: one of `character`, `location`, `prop`, `style`, `voice`, `other`.
- Optional root attributes/children before variants:
  - `<alias>...</alias>` elements (repeatable; unique per entity; bounded count).
  - `<summary>...</summary>` (at most one).
  - `<voice provider="<id>" voice-id="<id>" speech-rate="<0.5–2.0>" pitch-semitones="<-12–12>" ... />` (at most one; `provider` and `voice-id` required; optional `reference-audio` and `emotion-default`). Used for TTS/speaker bindings.
- Variants:
  - At least one `<variant id="<variant-id>" name="<variant-name>">`; exactly one must have `id="default"`.
  - Each variant requires exactly one `<desc>...</desc>`; optional `<alias>` and any number of `<media ... />` elements follow.
- Media bindings:
  - `<media id="<media-id>" src="<project-relative-path>" name="<optional-label>" />` (optional `<alias>` children inside a non-self-closing `<media>`).
  - `src` must start with `media/imports/` or `media/outputs/`; parent traversal (`../`), absolute paths, backslashes, and unsupported path characters are forbidden. The first `<media>` is the variant's primary media; when audio is needed, the first audio media is used.
  - Saving a generated result into an entity (Save to entity or Save as new variant) copies it into `media/imports/` as an independent file. Never point an entity binding at a canvas node's un-adopted output.
  - Voice entities bind audio media; image generation is disabled for `voice` entities.
- Aliases are at most 8 per object, each 1–64 Unicode scalars without control characters; duplicate aliases on one object are rejected.
- XML constraints: no DTD, namespaces, or processing instructions; no nested markup inside `<desc>` or `<summary>`. Escape `&` as `&amp;` and `<` as `&lt;`.

## Minimal valid example

```xml
<entity id="linxiao" kind="character" name="Lin Xiao">
  <alias>Xiao</alias>
  <summary>Protagonist with a faint scar near the left brow.</summary>
  <variant id="default" name="Young">
    <desc>Short dark hair, weathered indigo robe.</desc>
    <media id="front" src="media/imports/linxiao_front.png" name="Front portrait" />
  </variant>
  <variant id="elder" name="Elder">
    <desc>Silver hair and beard, dark wool coat.</desc>
  </variant>
</entity>
```

## Common errors

- Missing `<variant id="default">`, or defining two default variants.
- Using a `default="true"` attribute (invalid; use `id="default"`).
- Omitting `<desc>` inside a variant, adding duplicate `<summary>` elements, or placing a media element before `<desc>`.
- Using `../`, absolute paths, or a directory outside `media/imports/` and `media/outputs/` in `src`.
- Creating image generation nodes for a `voice` entity instead of audio nodes.
