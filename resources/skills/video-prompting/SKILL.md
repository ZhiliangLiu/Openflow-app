---
name: video-prompting
description: 'Model-specific video prompt syntax and structural constraints for Seedance, MiniMax H3 and local title-card generation nodes.'
metadata:
  version: "3.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Rule sources

The format rules have one owner each. Read the matching workflow-owned file before writing (load `workflow` with its relative `reference`, for example `references/methods/formatRules/seedance.md`) and do not keep a second summary here:

| Model | Rule file | Covers |
|---|---|---|
| Seedance | [seedance.md](../workflow/references/methods/formatRules/seedance.md) | 13-block order, reference binding, shot markers, lens locks, capacity, multi-segment joining |
| MiniMax H3 | [minimaxH3.md](../workflow/references/methods/formatRules/minimaxH3.md) | Three-key and six-key structures, shot markers, tags, dialogue and lip sync, retention words, fixed sentences |

Use one format per film; read the matching rule file before writing. The [H3 conversion table](../workflow/references/methods/formatRules/minimaxH3.md#1-when-to-choose-h3) covers what a switch loses.

## Writing a prompt for a dependent shot

Prompt syntax is the last step. Do the few reads and visual checks the shot depends on, then write the sealed prompt:

1. **Recover the story the shot depends on.** Find prior story, current and next beats, and the last relevant appearance even when nonadjacent, using `getCanvas` for same-canvas nodes, `semantic_query` for script/storyboard/entity/node IDs, and `read` for files. When persistent or temporary states, flashbacks or approved changes affect the shot, use `narrative-continuity` for S4–S5 drafting too, not only final review.
2. **Inspect the actual visual state.** Look at selected frames from relevant adopted clips plus the actual adopted opening still with `view_reference`, as `video-analysis` describes. Reuse labelled images already current in context and request only missing, stale or ambiguous frames; never claim inspection from text or metadata. Match visible contacts/grip, direction/velocity, camera framing/axis/move, gaze/emotion, and the ending state the next shot or continuation assumes.
3. **Reconcile intent with actual footage.** Write from a valid realized state; if adopted footage differs from storyboard, record the actual-versus-intent conflict and decide with the user whether to match it or repair with approved compute. Do not auto-adopt a clear identity drift, extra prop or plot mistake as canon; flag it and choose a clean handover frame or approved repair per `shot-continuity`/`narrative-continuity`.
4. **Write the sealed prompt in the active format.** Restate needed state, action, contacts, camera, light and sound; never point at documents or sections, and never use "continue from previous clip" or "same as above". Follow the matching format file for block/key order, limits and fixed sentences.

Before writing, classify the shot's relationship to its predecessor — uninterrupted same-camera continuation, cut/reverse angle, or intended time skip — because they take different opening inputs, not one "match the last frame" rule. Use `shot-continuity` for adjacent-state matching when in scope, and [long-video-chaining](../long-video-chaining/SKILL.md) for the per-clip opening-role decision (a tail frame is an ordinary reference by default; a composed verified opening still, or a qualifying continuous-take handover frame, is `first-frame`) and handover wiring; if the node's actual opening input is missing or mismatched, flag the discrepancy and propose the specific correction without silently overriding an approved input.

Mechanical edits — a typo, spacing, label, or reordering a required block without changing content — skip story recovery and frame inspection. Any change to state, action, contact, camera or shot meaning does the reads above. Prompt-only edits and prompt-help proposals change only prompt text: they may flag an input mismatch or advise the specific correction in the allowed response or proposal summary, but they never rewrite the storyboard, mutate `<inputs>` wiring, adopt an input, launch compute, create a new node, generate media, retry a generation or promise continuity. Saving a node, generating and retrying remain separate actions under explicit compute authorization.

## Source versus compiled examples

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, write semantic `@{...}` references in `<prompt>`, and plain **unbraced** semantic addresses in `<inputs>` `target` attributes (for example `<ref role="first-frame" target="shot01#t=4.2s" />`). Never put `@{...}` braces inside a `<inputs>` target and never hand-write model-native markers such as Seedance `{{ref N}}` or MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>` in source. The protocol owns exact target syntax; use `reference-binding` when choosing references, selectors and input roles.

The compiler translates source `@{...}` automatically: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image 2.1 `<imageN>`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. Preview Compilation in the Inspector shows the exact translated prompt. Never copy compiled native markers or prose back into XML source.

In video prompts a bare character reference `@{character}` or `@{character/variant}` compiles to the model's native marker followed by visual description with no name; `#name` is for text prompts and quoted spoken dialogue only and warns outside quotes. On first appearance write `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase for hair, outfit and build, reuse that phrase verbatim across shots, then refer by pronoun or visual role (`她`, `红衣女子`), never by name. Names appear only inside quoted spoken lines; nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.

Image, video and audio generation prompts never reference documents or sections; write needed script/storyboard content directly into the prompt. Document references belong in text generation nodes only. For wording, constants and positive phrasing use `workflow` method `promptWriting` (`references/methods/promptWriting.md`). For previous-clip handover/continuity use `shot-continuity` or `video-analysis` when in scope; for reviewing generated frames against intended facts use `visual-review`. These are direct conditional pointers, not prerequisites. For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — read [long-video-chaining](../long-video-chaining/SKILL.md) on demand for the per-clip first-frame decision, handover frames, FL2V vs R2V physics and `sequence` vs `first-frame` wiring; it also covers shots over 15s and multi-segment long takes. A cut, reverse angle or intended time skip does not require same-camera handover wiring; by default keep the previous tail frame as an ordinary reference with canonical portraits rather than binding `first-frame`.

## Literal visual language

Describe only what the camera can see — shape, proportion, colour, material, texture, light, pose and motion. Never write metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object should actually be in the frame; replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the concrete light, lens, material and framing they stand for. Quoted spoken dialogue is exempt. See the [image-prompting mapping table](../image-prompting/SKILL.md#literal-visual-language) for common figurative phrases and literal rewrites.

## Source example (XML, not compiled)

Illustrative `shot07` source showing semantic references in `<prompt>`, an unbraced target in `<inputs>`, and description-only entity references that bind no media so the only structured input is `first-frame`. It is a syntax example; follow the active format's full block order for a real prompt.

```xml
<video-gen id="shot07" name="Cup handover">
  <params provider="studio" model="video-preview" duration="4" aspect-ratio="16:9" />
  <inputs>
    <ref role="first-frame" target="keyframe07" />
  </inputs>
  <prompt>Fixed medium two-shot at a cafe table: screen left, @{alice/winter#desc}, right hand gripping the handle of one upright cup; screen right, @{bob#desc}, left palm flat under the base; both gaze at the cup; overcast daylight from frame left. 0.0–1.2 s his left palm presses under the base while her right fingers stay on the handle. 1.2–2.8 s his left forearm takes a share of the weight with both hands still supporting the cup. 2.8–3.6 s his left hand takes full weight as her fingers open and clear the handle. 3.6–3.84 s she withdraws her right hand back toward herself on screen left; both keep looking at the cup; the camera stays fixed.</prompt>
</video-gen>
```

## Local title cards

The local title-card model renders a still image (or a solid color) plus optional overlay text into a video clip with FFmpeg. It is free, runs locally, needs no API key, and always appears with the other video models. Use it for intertitles and chapter titles, time/place stamps, freeze-frame captions, photo memory shots, logo/end cards, and title cards between shots in Assemble Film.

Node shape: a normal `<video-gen>` node with provider `openflow-local` and model `title-card`:

- `<prompt>` is the literal on-screen text, line breaks included; an empty prompt draws no text. Do not write `@{...}` references in a title-card prompt (the compiler rejects them); entity or shot references are not rendered by this model.
- Background image: at most one `<ref role="first-frame" target="..." />`. For a freeze frame from a clip, use a frame selector on the clip target, for example `target="shot01#last"` (or `#t=...` / `#f=...`). Omit `<inputs>` to use the solid `background_color`.
- The output is one MP4 with a silent AAC track, so film concatenation keeps audio continuity.

Parameters and defaults (all optional; omit to use the defaults):

| Key | Values / type | Default |
| --- | --- | --- |
| `duration` | seconds 0.5–60 | `5` |
| `ratio` | `16:9`, `9:16`, `1:1`, `4:3`, `21:9` | canvas aspect ratio when unset (fallback `16:9`) |
| `resolution` | `720p`, `1080p`, `4k` | `1080p` |
| `fps` | `24`, `25`, `30` | `24` |
| `layout` | `center`, `lower-third`, `top-left`, `bottom-left`, `none` | `center` |
| `font_size` | `small`, `medium`, `large`, `xlarge` | `large` |
| `text_color` | hex color | `#FFFFFF` |
| `text_style` | `plain`, `shadow`, `box` | `shadow` |
| `background_color` | hex color | `#000000` |
| `fit` | `cover`, `contain` | `cover` |
| `motion` | `static`, `push-in`, `pull-out`, `pan-left`, `pan-right` | `static` |
| `look` | `none`, `dim`, `mono`, `sepia`, `blur` | `none` |
| `fade_in` / `fade_out` | seconds 0–3 | `0.5` / `0.5` |
| `text_fade` | `true`, `false` | `true` |
| `font` | optional font family override | auto |

Example:

```xml
<video-gen id="chapter-two" name="第二章">
  <params provider="openflow-local" model="title-card" duration="3" background_color="#1B1B1B" text_color="#F5E6C8" layout="center" />
  <prompt>第二章
雨夜来客</prompt>
</video-gen>
```

The Inspector shows a live preview frame at the node's aspect ratio and grouped Text, Picture, Timing and Output controls. Rendering needs FFmpeg (with the `drawtext` filter and a CJK-capable font for Chinese text); preview and render errors explain which part is missing.

## Delivery check

1. Save the complete prompt in its semantic file — `canvases/<canvas>/nodes/<id>.xml` for a generation recipe, or `docs/<id>.md` for a standalone prompt. Writing the node XML creates its generation card; add a `note` with the same text in `data.text` via `addCanvasNode` only when a readable canvas card is needed. The semantic file stays the source of truth.
2. Run the self-check owned by the chosen format and report it line by line with a basis: [Seedance self-check](../workflow/references/methods/formatRules/seedance.md#13-pre-handover-self-check) and [H3 self-check](../workflow/references/methods/formatRules/minimaxH3.md#11-pre-handoff-self-check). Write "unchecked" for anything not verified; never write a vague "all passed". Confirm block/key order, reference numbering, duration limits and fixed sentences, and that no analysis, revision notes or self-check lines leaked into the prompt body.
3. This prompt self-check is not a visual review of generated media: after an authorized generation run, inspect actual frames with `visual-review`, record what passed or failed, and never claim visual inspection from the prompt or metadata.
