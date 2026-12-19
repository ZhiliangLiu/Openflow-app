---
name: reference-binding
description: 'Choose Openflow references, selectors and input roles for a generation prompt.'
metadata:
  version: "1.0.0"
  displayName: Reference binding
  author: Openflow
---

# Reference binding

Use when choosing references, selectors or input roles for a generation node, or repairing a binding that duplicates media, drops an image or exceeds slots. `protocol/mentions` owns grammar/scope; `protocol/gen-node` owns `<inputs>` roles and node XML. Binding never generates or adopts; the user adopts.

## Method

1. **Need before slot.** Give each attribute the prompt must deliver — identity, current state, room geometry, prop structure, pose/action, camera/framing, light, style — one owner (`reference-analysis`). Inspect the actual picture when contents matter: reuse a visible unambiguous image, else call read-only `view_reference` with unbraced semantic addresses for the selected variant/media/frame (including when `image_id` is missing or `lookup="view_reference"` or only text is supplied). Never bind by filename/description and call it visually checked.

2. **Form for the job.** `@{id}` / `@{id/variant}` binds primary media and expands description; in image/video prompts a Character compiles to marker + description with no name. `#desc` gives description only and binds no media; `#image` gives the neutral slot marker only and binds the primary image (or video first frame); `#name`/`#summary` are text only (a Character's `#name` in image/video prompts is for quoted dialogue only). `@{shot07#first}`, `#last`, `#f=0`, `#t=2.5s`, `#at=80%` bind explicit frames; `@{media:imports/...}` binds that media path. Use percentages before timing is known, target-variant addresses for state, and `#image` when the image is the sole face source; `#desc` drops the image slot, so do not use it when the image must bind. Bare references are fine when both text and primary media are wanted. In image/video prompts, first appearance uses `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase (hair, outfit, build) reused verbatim across shots, then pronoun or visual role (`她`, `红衣女子`), never the name. Names only inside quoted spoken lines; literal-meaning nicknames or diminutives (`小X`) never outside dialogue.

3. **Variant precedence and scope.** Bind `@{alice/winter#image}` rather than `@{alice#image}` for winter state; never bind default and variant for one attribute. Resolve in node canvas scope then Global Library; never reference another canvas's node (promote its output into an entity variant first). Image/video/audio prompts never reference documents or sections. Use only IDs, variants, nodes and media paths present in context, `semantic_query` results or the user's request; never invent them.

4. **Structured roles only when the slot is not inline.** Inline `@{...}` already binds its media slot; do not repeat it in `<inputs>`. Structured inputs cover roles not written inline (`first-frame`, `last-frame`, `reference-image`, `style-reference`, `control-depth`, `reference-video`); targets are unbraced semantic addresses, for example `<ref role="first-frame" target="keyframe07" />`. Use only roles the model declares; `target="alice/default#image"` may accompany inline `@{alice/winter#desc}` because they are different jobs. Obey capacity and exclusive role groups (mixed first/last-frame with reference roles on an exclusive model is invalid). Choose the role from what the image is: a composed verified opening still can be `first-frame`; character portraits/canonical looks, location or scene sheets and prop sheets are `reference-image`; a previous clip's tail frame is `reference-image` by default for layout, blocking, wardrobe, lighting and colour, becoming `first-frame` only for a qualifying continuous-take handover as decided in `long-video-chaining` (a new face not identifiable in the tail keeps it as a reference with its canonical portrait unless a schema-gated exception or composed opening still applies). Use the compiler for native markers; never hand-write `{{ref 1}}`, `<Picture 1>` or `Image 1`.

5. **Role sentences and edits.** Give each bound reference one sentence stating what it supplies and does not ("`@{alice/winter#image}` supplies only face, hair and winter coat; camera, pose and light come from the prompt"), bind it to one screen position/function, and mention inline references in intended slot order (structured inputs first, then inline first appearance) so faces do not swap. One owner per attribute; priority identity > space/action > optics/light > style. Style entities expand with `style:` and prefer the style-reference slot; keep the reference instead of pasting text. Preserve existing references during edits unless the user asks to remove one; changing `#desc` to `#image` keeps the reference but changes its contribution. Before delivery verify every reference resolves, no media duplicates, each has a clear job and matches the shot.

## Example

Fictional `episode01`; identifiers illustrative. Inline prompt:

```text
Medium two-shot at the cafe table, fixed camera at eye level on the aisle side. On frame left, @{alice/winter#image} faces frame right, right hand gripping the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base; both look down at the cup. @{media:imports/cafe-ref.png} supplies only the room layout and counter, not the camera.
```

`<inputs>` targets are unbraced and never repeat an inline prompt reference. Pitfalls: binding from metadata without viewing; braces in structured targets; native source markers; repeated inline + `<inputs>` refs; silently dropped `#desc`/`#image`; binding `default` over target variant; omitting role sentences; `#name` or plain names outside dialogue in image/video prompts; invented IDs, cross-canvas node refs, documents in media prompts, invalid roles/capacity, assuming binding generates/adopts.
