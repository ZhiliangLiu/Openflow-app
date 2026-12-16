---
name: protocol/entity
description: 'Openflow V3 entity XML schema under entities/*.xml: kinds, variants, media bindings, aliases, and validation rules.'
metadata:
  version: "2.0.0"
  displayName: Entity XML protocol
  author: Openflow
---

# Entity XML Protocol (`entities/*.xml`)

## Schema

- Root element: `<entity id="<symbol-id>" kind="<kind>" name="<display-name>">`.
- Valid `kind` values: `character`, `location`, `prop`, `style`, `voice`, `other`.
- Optional children before variants:
  - `<alias>...</alias>` (repeatable; unique per entity; bounded count).
  - `<summary>...</summary>` (at most one).
- Variants:
  - One or more `<variant id="<variant-id>" name="<variant-name>">`.
  - Exactly one variant must have `id="default"`.
  - Each variant requires exactly one `<desc>...</desc>`.
  - Optional `<alias>...</alias>` and `<media ... />` elements inside `<variant>`.
- Media bindings:
  - `<media id="<media-id>" src="<project-relative-path>" name="<optional-label>" />` (or with child `<alias>` elements).
  - `src` must start with `media/imports/` or `media/outputs/`. Parent traversal (`../`) and absolute paths are forbidden.
  - First `<media>` in document order is the default media for that variant.
  - Generated images saved to an entity must be stored as independent copies under `media/imports/` (never pointing `<media src="...">` directly at `media/outputs/`), so rerunning or pruning generation takes never breaks entity assets.
  - `voice` entities do not accept image media bindings.
- XML constraints: no DTD, no namespaces, no processing instructions, no nested markup inside `<desc>` or `<summary>`. Escape `&` as `&amp;` and `<` as `&lt;`.

## Minimal Valid Example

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

## Common Errors

- Missing `<variant id="default">` or defining two `id="default"` variants.
- Using `default="true"` attribute (invalid attribute; use `id="default"`).
- Omitting `<desc>` inside a `<variant>` or adding duplicate `<summary>` elements.
- Using `../` or absolute paths in `src`.
