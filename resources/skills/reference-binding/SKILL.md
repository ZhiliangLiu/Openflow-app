---
name: reference-binding
description: 'Choose Openflow references, selectors and input roles for a generation prompt.'
metadata:
  version: "1.0.0"
  displayName: Reference binding
  author: Openflow
---

# Reference binding

Use when choosing references, selectors or input roles for a generation node, or repairing a binding that duplicates media, drops an image, or exceeds slots. Complete grammar/scope is owned by `protocol/mentions`; `<inputs>` roles and node XML by `protocol/gen-node`. Binding never generates or adopts; the user adopts.

## Method

1. **Decide the need before the slot.** List each attribute the prompt must deliver — identity, current state, room geometry, prop structure, pose/action, camera/framing, light, style — and its one owner (see `reference-analysis`). Inspect the actual picture when contents matter: reuse a visible unambiguous image; otherwise call read-only `view_reference` with unbraced semantic addresses to inspect the actual selected variant/media/frame, including when an input handle is unavailable (`image_id` missing or `lookup="view_reference"`) or only text is supplied. Never bind by filename/description and call it visually checked.

2. **Choose the form for its job.** Use `protocol/mentions` for full syntax.

   | Need | Form | Contributes | Binding effect |
   |---|---|---|---|
   | name + description + primary media | `@{alice}` or `@{alice/winter}` | image/video Character: slot marker + description, no name; text prompts and other entities: name + description | binds primary media |
   | description only | `@{alice#desc}` or `@{alice/winter#desc}` | exact description | binds no media |
   | media only | `@{alice#image}` or `@{alice/winter#image}` | neutral slot marker | binds primary image (or video first frame) |
   | explicit node output/frame | `@{shot07#first}`, `@{shot07#last}`, `@{shot07#f=0}`, `@{shot07#t=2.5s}`, `@{shot07#at=80%}` | neutral marker for that output/frame | binds explicit output/frame |
   | direct project media | `@{media:imports/cafe-ref.png}` | neutral file marker | binds that media path |
   | name/summary only | `@{alice#name}`, `@{alice#summary}` | text only; a character's `#name` in image/video prompts is for quoted dialogue only | binds no media |

   Use percentages before timing is known, target-variant addresses when state matters, and `#image` when a photograph must be the sole face source. `#desc` drops the image slot; do not use it when the image must bind. Bare references are fine when both expanded text and primary media are wanted. In image/video prompts a bare Character reference contributes marker + description without the name; on first appearance prefer `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase (hair, outfit, build) reused verbatim across shots, then refer by pronoun or visual role (`她`, `红衣女子`), never by name. Names only inside quoted spoken lines; nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.

3. **Apply target variant precedence and scope.** Bind `@{alice/winter#image}` rather than `@{alice#image}` for winter state; do not bind default and variant for one attribute. Resolve in node canvas scope then Global Library; never reference another canvas's node (promote its output into an entity variant first). Image/video/audio prompts never reference documents or sections. Use only IDs/variants/nodes/media paths present in context, `semantic_query` results or the user's request; never invent them.

4. **Bind structured roles only when the slot is not inline.** Inline `@{...}` already binds its matching media slot; do not repeat it in `<inputs>`. Structured inputs cover roles not written inline, such as `first-frame`, `last-frame`, `reference-image`, `style-reference`, `control-depth` or `reference-video`. Targets are unbraced semantic addresses, for example `<ref role="first-frame" target="keyframe07" />`. Use only roles the model declares; `target="alice/default#image"` may accompany inline `@{alice/winter#desc}` because they are different jobs. Do not duplicate a reference; obey capacity and exclusive role groups (mixed first/last-frame with reference roles on an exclusive model is invalid). Choose the role from what the image is: a composed, verified opening still can be `first-frame`; character portraits/canonical looks, location or scene sheets and prop sheets are `reference-image`; the previous clip's tail frame is `reference-image` by default for layout, blocking, wardrobe, lighting and colour, becoming `first-frame` only for a qualifying continuous-take handover as decided in `long-video-chaining`. A new face not identifiable in the tail frame keeps the tail as a reference with its canonical portrait unless a schema-gated exception or composed opening still applies. Use the compiler for native markers; never hand-write `{{ref 1}}`, `<Picture 1>` or `Image 1`.

5. **Write one role sentence per bound reference.** State what it supplies and does not ("`@{alice/winter#image}` supplies only face, hair and winter coat; camera, pose and light come from the prompt"). Bind each reference to one screen position/function; mention inline references in intended slot order (structured inputs first, then inline first appearance) so faces do not swap. One attribute has one owner; conflict priority is identity > space and action > optics and light > style. Style entities expand with `style:` and prefer the style-reference slot; keep the reference rather than pasting style text.

6. **Preserve bindings during edits.** Keep existing references unless the user asks to remove one. Changing `#desc` to `#image` keeps the reference but changes its contribution; never silently drop it. Before delivery verify every reference resolves, no media duplicates, each has a clear job and matches what the shot shows.

## Short example

Fictional `episode01`; identifiers illustrative. Inline prompt:

```text
Medium two-shot at the cafe table, fixed camera at eye level on the aisle side. On frame left, @{alice/winter#image} faces frame right, right hand gripping the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base; both look down at the cup. @{media:imports/cafe-ref.png} supplies only the room layout and counter, not the camera.
```

Valid structured description-plus-identity variant sheet node:

```xml
<image-gen id="alice-winter-sheet" name="Alice Winter Sheet">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="alice/default#image" />
  </inputs>
  <prompt>@{alice/winter#desc} Four-view character sheet: keep the same face and build across all views; hands empty; neutral grey background.</prompt>
</image-gen>
```

The structured target has no braces; inline references bind their media slots once.

## Pitfalls

- Treating viewing as binding or binding from metadata without inspecting the actual selected picture when it matters.
- Braces inside a structured `target`, native source markers, repeated inline + `<inputs>` references, or silently dropped `#desc`/`#image` references.
- Binding `default` over the target variant, using `#desc` when the image must bind, or omitting role sentences so background/pose/sheet light leaks.
- Using a character's `#name` or plain name outside quoted dialogue in an image/video prompt; use `#image` or a bare reference plus a fixed visual anchor phrase and pronouns/visual roles.
- Inventing IDs, cross-canvas node references, documents in media prompts, invalid roles/capacity, or assuming binding generates/adopts.

## Checks

- [ ] Each bound reference has a purpose and one owning attribute; conflicts are resolved or flagged.
- [ ] Form matches the need and target-variant precedence; addresses resolve in scope and are not invented.
- [ ] Structured targets are unbraced, use valid roles, are not duplicated inline, and fit role groups/capacity.
- [ ] Role sentences state supplies/does-not-supply; slot order matches; existing references survive a refine; viewing, binding, generation and user adoption stay separate.
