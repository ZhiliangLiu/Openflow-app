---
name: reference-binding
description: 'Choose Openflow references, selectors and input roles for a generation prompt.'
metadata:
  version: "1.0.0"
  displayName: Reference binding
  author: Openflow
---

# Reference binding

Use when choosing which references, selectors or input roles a generation node uses, or when repairing a binding that duplicates media, drops the intended image, or exceeds a model's slots. Complete address/selector grammar and scope rules are owned by `protocol/mentions`; `<inputs>` roles and node XML are owned by `protocol/gen-node`. Read those owners for syntax not summarized here.

## Method

1. **Decide the need before the slot.** List each attribute the prompt must deliver — identity, current state, room geometry, prop structure, pose/action, camera/framing, light, style — and the one source that should own it (the `reference-analysis` skill covers inspecting actual pictures, assigning ownership and resolving conflicts). Inspect actual pictures with `view_reference` when their contents matter; viewing is read-only and separate from binding. Never bind by filename or description and call it visually checked.

2. **Choose the reference form for its job.** These are the core choices; use `protocol/mentions` for the complete address and selector grammar and scope rules.

   | Need | Form | What it contributes | Binding effect |
   |---|---|---|---|
   | name + full description + primary media | `@{alice}` or `@{alice/winter}` | both text and primary image/video | binds the variant's primary media |
   | description text only | `@{alice#desc}` or `@{alice/winter#desc}` | exact description only | binds no media |
   | media only, no descriptive text | `@{alice#image}` or `@{alice/winter#image}` | neutral slot marker only | binds the primary image (or a video's first frame) |
   | explicit node output or frame | `@{shot07#first}`, `@{shot07#last}`, `@{shot07#f=0}`, `@{shot07#t=2.5s}`, `@{shot07#at=80%}` | neutral slot marker for that output/frame | binds the explicit output or frame |
   | direct project media | `@{media:imports/cafe-ref.png}` | neutral slot marker for that file | binds that media path |
   | name or summary only | `@{alice#name}`, `@{alice#summary}` | text only | binds no media |

   Use percentages (`#at=80%`) before exact timing is known. Use the target variant's address when its state matters; `#desc` is the text-only form and drops the image slot, so do not use it when the image must bind. `#image` is the media-only form — use it when a character photograph must be the sole source of a face so the expanded description does not compete with the image. Bare references are convenient when both expanded text and primary media are wanted and harmless.

3. **Apply target variant precedence and scope.** Bind `@{alice/winter#image}` rather than `@{alice#image}` when the shot uses Alice's winter state; do not bind default and variant for the same attribute. Check the address in the node's canvas scope first, then Global Library; never reference a node from another canvas (promote its output into an entity variant first). Image, video and audio prompts never reference documents or document sections. Use only IDs, variants, nodes and media paths present in context, a `semantic_query` result or the user's request; never invent them.

4. **Bind structured roles only when the slot is not written inline.** Inline `@{...}` in `<prompt>` already binds its matching media slot; do not repeat the same reference as a structured `<inputs>` binding. Structured `<inputs>` is for roles not written inline, such as `first-frame`, `last-frame`, `reference-image`, `style-reference`, `control-depth` or `reference-video`. A structured target is an unbraced semantic address — no `@{...}`:

   ```xml
   <inputs>
     <ref role="first-frame" target="keyframe07" />
   </inputs>
   ```

   A role is chosen only from the node model's declared roles; for example `reference-image` uses `target="alice/default#image"` when you need the base identity image without repeating an inline `@{alice/winter#desc}` reference.

   A description-only prompt entry and a structured identity image may coexist when they are different addresses doing different jobs, for example `@{alice/winter#desc}` in the prompt plus `target="alice/default#image"` to keep the base identity. Do not duplicate the same reference in both places. Follow the model's declared input roles, reference capacity and exclusive role groups; an unsupported role, over-capacity binding or mixed first/last-frame with reference roles on a mutually exclusive model is invalid. Use native syntax only through the compiler — never hand-write markers such as `{{ref 1}}`, `<Picture 1>` or `Image 1`.

5. **Write one role sentence per bound reference.** Say what the reference supplies and what it does not: "`@{alice/winter#image}` supplies only Alice's face, hair and winter coat; camera, pose and light come from this prompt." Bind each reference to one screen position or function, mention inline references in intended slot order (structured inputs come first, then inline first appearance), and keep multiple people position-bound so faces do not swap. One attribute has one owner; the priority on conflict is identity > space and action > optics and light > style. Style entities expand with `style:` and prefer the style-reference slot; keep the reference instead of pasting style text.

6. **Preserve bindings during edits.** Keep existing references unless the user explicitly asks to remove one. Changing `#desc` to `#image` keeps the reference while changing what it contributes; never silently drop the reference. Before delivery, verify every reference resolves, no media is duplicated, each reference has a clear job, and references match what the shot actually shows.

## Short example

Fictional `episode01`; identifiers are illustrative.

Inline image prompt:

```text
On the left at the cafe counter, @{alice/winter#image} holds the cup. @{media:imports/cafe-ref.png} supplies only the room layout and counter, not the camera; camera at the entrance, eye level.
```

Valid structured description-plus-identity setup for a variant sheet node:

```xml
<image-gen id="alice-winter-sheet" name="Alice Winter Sheet">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="alice/default#image" />
  </inputs>
  <prompt>@{alice/winter#desc} Four-view character sheet: keep the same face and build across all views; hands empty; neutral grey background.</prompt>
</image-gen>
```

The structured target has no braces; the inline prompt reference in the first example binds the image slot once.

## Pitfalls

- Treating `view_reference` as a binding operation, or binding from metadata without viewing when the actual picture matters.
- Writing braces inside a structured `target` (`target="@{alice/default#image}"`), or using model-native markers in source.
- Repeating the same reference inline and in `<inputs>`, or dropping `#desc`/`#image` so the media/text contribution changes unintentionally.
- Binding `default` instead of the target variant, or using `#desc` when the image must be the sole face source.
- Binding two references for the same attribute, or omitting role sentences so background, pose or sheet light leaks in.
- Inventing IDs, referencing a node in another canvas, using documents in image/video/audio prompts, or exceeding capacity/role rules.
- Hand-writing selectors or frame syntax not supported by `protocol/mentions`.

## Checks

- [ ] Each bound reference has a purpose and one owning attribute; conflicts are resolved or flagged.
- [ ] The form matches the need: bare text+media, `#desc` text only, `#image` media only, explicit frame/output, or media path.
- [ ] Target variant is preferred for its state; all addresses resolve in scope and are not invented.
- [ ] Structured targets are unbraced, have valid roles, are not duplicated inline, and obey the model's role groups and capacity.
- [ ] Role sentences state what each reference supplies and does not supply; slot order matches intended order.
- [ ] Existing references survive a refine unless the user explicitly asked to remove one.
- [ ] Viewing, binding and generation are kept as separate steps.
