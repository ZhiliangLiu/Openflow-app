---
name: protocol/mentions
description: 'Openflow V3 semantic reference syntax @{...}: symbol addresses, media paths, and #selectors.'
metadata:
  version: "2.0.0"
  displayName: Mentions and selectors protocol
  author: Openflow
---

# Semantic References & Selectors (`@{...}`)

## Address Forms

- Symbol: `@{<id>}` (entity, generation node, or document).
- Member: `@{<id>/<member>}` (entity variant, entity media ID, document heading anchor, or node marker ID).
- Direct media file: `@{media:imports/<path>}` or `@{media:outputs/<path>}`.
- Never use physical relative file paths (`../`) inside references.

## Selectors (`#<selector>`)

Append `#<selector>` to force a specific projection:

| Selector | Meaning |
| --- | --- |
| `#name` | Display name |
| `#summary` | Entity or document summary |
| `#desc` | Variant text description |
| `#image` | Default or bound image media |
| `#output` | Latest generated output of a node |
| `#first` | First frame of a video |
| `#last` | Last frame of a video |
| `#t=<time>` | Frame at timestamp: `#t=2.5s`, `#t=2500ms`, `#t=1:02.5` |
| `#f=<index>` | Frame at 0-based frame index (`#f=24`) |
| `#at=<ratio>` | Frame at relative position from `0` to `1`, or as a percentage (`#at=0.5` or `#at=50%`) |

## Examples

- `@{linxiao}` — default variant of entity `linxiao`.
- `@{linxiao/elder#desc}` — text description of variant `elder`.
- `@{linxiao/default#image}` — default image of variant `default`.
- `@{shot01#last}` — last frame of video node `shot01`.
- `@{shot01#t=2.5s}` / `@{shot01#t=2500ms}` — frame at 2.5 seconds.
- `@{shot01#f=24}` — zero-based frame 24.
- `@{shot01#at=50%}` / `@{shot01#at=0.5}` — frame halfway through the clip.
- `@{media:imports/ref.mp4#t=3800ms}` — frame at 3.8 seconds from imported video.

## Prompt Authoring

- Inside Openflow `canvases/<canvas>/nodes/*.xml` always hand-write semantic `@{...}` references (`@{node-id}`, `@{entity-id}`, `@{entity/variant}`) and let the compiler render model-native markers. Never hand-write model-native markers such as `{{ref 1}}`, `<Picture 1>`, `<Video 1>`, `<Audio 2>`, `<image1>`, `<<<image_1>>>`, or `Image 1` (or localized variants of them) in the XML source.
- The compiler translates semantic references to the model's native syntax: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image 2.1 `<imageN>`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. Numbering is 1-based in attachment order.
- When an upstream image, video, or audio generation node or an entity is referenced inline in a narrative `<prompt>`, write it directly as `@{su-bai-village}` (for example `Same face as @{su-bai-village}, now older with white hair`). Do not duplicate it in `<inputs>` and do not use `#output` on inline narrative references.
- Reserve `<inputs><ref role="..." target="..." /></inputs>` for structural/non-narrative slots: `first-frame`, `last-frame`, `control-pose`, `inpaint-mask`, `control-depth`, `style-reference`, `background-audio`, `lip-sync-audio`, and other explicit input roles. Use `role="sequence"` only for narrative/storyboard ordering with no frame passed.
- Referencing an upstream generation node that has not been generated yet is valid: Openflow builds the dependency edge automatically, runs upstream nodes first in cascade runs, and shows pending upstream slots in Preview Compilation. (`role="sequence"` is ordering-only and does not create a media/execution dependency.)
- For multi-segment long takes and handover frames, read [long-video-chaining](../../long-video-chaining/SKILL.md).

## Rules

- Run `semantic_query` before authoring references to confirm exact IDs and member names.
- Use `semantic_rename` to rename IDs safely across all referencing files.
- Choose the narrowest selector for clean staleness propagation:
  - Use `@{<entity>#desc}` or `@{<entity>/<variant>#desc}` when generating an entity's own reference image so updating the variant's media list does not make the generation node stale.
  - Use bare `@{<entity>}` or `@{<entity>/<variant>}` in shot/scene nodes when both the text description and primary image should be consumed and trigger staleness on update.
  - Use `<ref role="reference-image" target="<entity>/default#image" />` in `<inputs>` (a plain target, not an `@` reference) to bind only the primary image.
