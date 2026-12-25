---
name: protocol/mentions
description: 'Openflow V3 semantic reference syntax @{...}, selectors, scope rules, and fixes for scope diagnostics.'
metadata:
  version: "3.0.0"
  displayName: Mentions and selectors protocol
  author: Openflow
---

# Semantic References (`@{...}`)

## Address forms

- Symbol: `@{<id>}` resolves an entity, document, or same-canvas generation node.
- Member: `@{<id>/<member>}` resolves an entity variant or media binding, a document heading anchor, or a generation node time marker.
- Direct media: `@{media:imports/<path>}` or `@{media:outputs/<path>}`. Never use `../`, absolute paths, or files outside `media/imports/` and `media/outputs/`.

## Selectors (`#<selector>`)

| Selector | Meaning |
| --- | --- |
| `#name` | Display name; in image/video prompts a Character's `#name` is only for quoted dialogue (text prompts allow it; outside quotes warns) |
| `#summary` | Entity or document summary |
| `#desc` | Entity or variant description |
| `#anchor` | English visual anchor (`<anchor lang="en">`) of an entity or variant; without one it expands the description and emits the warning `project_model.ref.anchor_missing` |
| `#image` | Primary image of an entity, variant, image/video media, or image/video generation node; on a video this is its first frame |
| `#output` | Adopted output of a generation node (media or text output) |
| `#first` | First displayed frame of a video |
| `#last` | Last displayed frame of a video |
| `#t=<time>` | Frame at a timestamp: `#t=2.5s`, `#t=2500ms`, `#t=1:02.5` |
| `#f=<index>` | Frame at a zero-based frame index (`#f=24`) |
| `#at=<ratio>` | Frame at a relative position: `#at=0.5` (or `#at=50%`) |

Examples: `@{linxiao}` (default variant), `@{linxiao/elder#desc}`, `@{shot01#last}`, `@{shot01#t=2.5s}`, `@{script/s02}` (document section, valid in a text generation node prompt), `@{media:imports/ref.mp4#t=3800ms}`.

## Scope rules

- **Global scope = the Library:** `entities/**/*.xml` (characters, locations, props, styles, voices, other entities with variants and media) and `docs/**/*.md` (scripts, storyboards, lore, notes). Global symbols are visible from every canvas.
- **Canvas scope:** `canvases/<canvas>/canvas.json`, `canvases/<canvas>/nodes/<id>.xml`, and `canvases/<canvas>/results/`. One canvas is one production unit (for example one episode or sequence). A node ID lives in its canvas scope; the same node ID may exist in different canvases.
- **Scratch scope:** `.openflow/scratch/<session>/` belongs to temporary Inspector generation on an entity. It is never in Git, the Library, or a canvas. Agents must not write there.
- **References look upward only.** A canvas or scratch source resolves a root in its own scope first, then in Global. It can never resolve a node defined only in another canvas or scratch session.
- **Global sources never reference generation nodes.** Entities and documents live in Global and cannot reference any generation node. Documents never reference generation nodes.
- **Documents in prompts.** Only text generation nodes may reference documents and document sections, for example `@{ep01-script}` or `@{ep01-script/s02}`; a referenced heading must carry an explicit `{#s02}` anchor. Image, video, and audio generation prompts never reference documents or document sections: write the needed script, storyboard, dialogue, or action text directly into the prompt.
- **Sharing is promotion.** To reuse a generated result outside its canvas, save it into an entity variant (Save to entity or Save as new variant), then reference the entity. Never copy node IDs or node files across canvases.
- **Shadowing.** A local node with the same ID as a global entity or document shadows that global root inside its own canvas; the reference resolves to the local node and emits a warning.

## Scope diagnostic fixes

| Diagnostic | When it appears | Fix |
| --- | --- | --- |
| `project_model.ref.scope_violation` (error) | A reference names a root defined only in another canvas/scratch scope, or a global document/entity references a generation node. Other definitions are attached as related locations. | For cross-canvas output reuse, save the output into an entity variant (Save to entity), then reference `@{<entity>}`. Remove references to nodes in other scopes, and remove any document or entity reference to a generation node. The app also returns the hint `promote the output into an entity variant, then reference the entity`. |
| `project_model.ref.shadowed` (warning) | A canvas node references a node ID that also exists as a global entity or document; the local node wins in that canvas. The global definition is attached as a related location. | Rename the local node to a distinct ID with `semantic_rename` and `canvas` set to that canvas (the rename stays inside that canvas), or rename the global symbol if the local ID is the intended global one. The warning does not block use. |

## Tools

- Run `semantic_query` before authoring references. `search`, `category`, `target`, `suggestIdFor`, and `diagnosticsPath` work as described by the tool. Items carry `address` (usable directly in `@{...}` inside its scope), `qualifiedAddress` (for example `canvas:a::shot01`, `canvas:b::shot01`, `scratch:<session>::shot01`), and `scope`.
- Pass `canvas: "<canvas-id>"` to restrict generation-node results to one canvas while Global entities and documents remain visible. Omit `canvas` to query every scope. `target` resolves in the requested canvas when `canvas` is passed.
- Use `semantic_rename` to rename IDs safely. Pass `canvas` with `from` to rename a node only inside that canvas and update only references in that scope; rename a global symbol to update references in every scope.

## Selector choice

- `@{<entity>#desc}` or `@{<entity>/<variant>#desc}` expands only the description and binds no media; use it when the prompt should reference the entity by description without attaching its media.
- `@{<entity>#anchor}` or `@{<entity>/<variant>#anchor}` does the same with the English anchor; use it in an English prompt body when the look should be described without attaching media.
- Bare `@{<entity>}` or `@{<entity>/<variant>}` binds the primary media and expands text: text prompts keep the name and description of every entity, while image/video prompts follow the table below.
- Video models that take an English prompt body (MiniMax H3/Hailuo, Gemini Omni/Veo) expand a bare reference to the slot marker (Gemini Omni/Veo show none) followed by the variant's English anchor, with no display name or `<desc>`, for every entity kind. A variant without an English anchor expands as described above, so add the anchor when `<desc>` is not in English; see `protocol/entity`.
- A Character's `#name` is for text prompts and quoted dialogue only and warns outside quotes. For prompt-writing anchor phrasing, see `image-prompting` and `workflow` reference `references/methods/promptWriting.md`.
- `<ref role="reference-image" target="<entity>/default#image" />` in `<inputs>` binds only the primary image; see `protocol/gen-node` for `<inputs>` and `protocol/canvas` for derived cards and the reference rail.

Bare references in image/video prompts:

| Entity kind | Text after the marker |
| --- | --- |
| Character, Location | `<desc>` only; the display name is left out, because a name such as "Lin Xiao's bedroom" draws a person |
| Prop | Name and `<desc>`; `<desc>` only when the name contains a character's name or alias |
| Style | The short cue in the `default` variant |
| Other | Name and `<desc>` |

A style image, from `@{style}` or `@{style#image}`, binds as `style-reference` when the model has that slot, otherwise as the lowest-priority `reference-image` with a note that it supplies only style. By convention a style entity keeps the one-sentence cue and the style image in `default`, and its full guidelines in the `bible` variant without media; use `@{style/bible#desc}` only to generate the style confirmation image. The procedure is in `workflow` reference `references/globalStyle.md`.

## Authoring

- Write semantic `@{...}` references in XML and Markdown source. Never hand-write model-native markers such as `{{ref 1}}`, `<Picture 1>`, `<Video 1>`, `<image1>`, `<<<image_1>>>`, or `Image 1`; the compiler renders the model's syntax automatically. The only exception is a literal tag that the model's format file tells you to type.
- `<inputs>` targets use the same address grammar without `@{...}`; see `protocol/gen-node`.
- For multi-segment chaining and handover frames, read `long-video-chaining`.
