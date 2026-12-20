---
name: video-prompting
description: 'Write and edit video generation prompts across Seedance, MiniMax H3, and other video models, dependent-shot drafting, AI motion/performance rules, and free local title cards (openflow-local/title-card). Use for "write a video prompt", "format for Seedance or MiniMax H3", "make a title card or intertitle", or "edit this clip prompt".'
metadata:
  version: "3.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Rule sources

The format rules have one owner each. Read the matching workflow-owned file before writing (load `workflow` with its relative `reference`, for example `references/methods/formatRules/seedance.md`) and do not keep a second summary here:

| Model | Rule source | Covers |
|---|---|---|
| Seedance | `workflow` reference `references/methods/formatRules/seedance.md` | 13-block order, reference binding, shot markers, lens locks, capacity, multi-segment joining |
| MiniMax H3 | `workflow` reference `references/methods/formatRules/minimaxH3.md` | Three-key and six-key structures, shot markers, tags, dialogue and lip sync, retention words, fixed sentences |

Use one format per film; read the matching rule file before writing. The H3 conversion table (`workflow` reference `references/methods/formatRules/minimaxH3.md`, section "When to choose H3") covers what a switch loses.

## Writing a prompt for a dependent shot

Craft decisions for camera, framing, lighting, blocking, performance and motion belong to `shot-craft`. Prompt syntax is the last step. Do the few reads and visual checks the shot depends on, then write the sealed prompt:

1. **Recover the story the shot depends on.** Find prior story, current and next beats, and the last relevant appearance even when nonadjacent, using `getCanvas` for same-canvas nodes, `semantic_query` for script/storyboard/entity/node IDs, and `read` for files.
   - When persistent or temporary states, flashbacks or approved changes affect the shot, use `continuity` for S4–S5 drafting too, not only final review.
2. **Inspect the actual visual state.** Look at selected frames from relevant adopted clips plus the actual adopted opening still with `view_reference`, as `visual-review` describes. Reuse labeled images already current in context and request only missing, stale or ambiguous frames; never claim inspection from text or metadata.
   - Match visible contacts/grip, direction/velocity, camera framing/axis/move, gaze/emotion, and the ending state the next shot or continuation assumes.
3. **Reconcile intent with actual footage.** Write from a valid realized state; if adopted footage differs from storyboard, record the actual-versus-intent conflict and decide with the user whether to match it or repair with approved compute. Do not auto-adopt a clear identity drift, extra prop or plot mistake as canon; flag it and choose a clean handover frame or approved repair per `continuity`.
4. **Write the sealed prompt in the active format.** Restate needed state, action, contacts, camera, light and sound; never point at documents or sections, and never use "continue from previous clip" or "same as above" (video models have no prior prompt context). Follow the matching format file for block/key order, limits and fixed sentences.

Before writing, classify the shot's relationship to its predecessor — uninterrupted same-camera continuation, cut/reverse angle, or intended time skip — because they take different opening inputs. Use `continuity` for adjacent-state matching when in scope, and `long-video-chaining` for the per-clip opening-role decision (`first-frame` versus ordinary `reference-image`) and handover wiring.

If the node's actual opening input is missing or mismatched, flag the discrepancy and propose the specific correction without silently overriding an approved input.

For an uninterrupted same-camera continuation of any duration, read `long-video-chaining` on demand; a cut, reverse angle or intended time skip does not require same-camera handover wiring.

Mechanical edits — a typo, spacing, label, or reordering a required block without changing content — skip story recovery and frame inspection; any change to state, action, contact, camera or shot meaning does the reads above.

Prompt-only edits and prompt-help proposals change only prompt text: they may flag an input mismatch or advise the specific correction in the allowed response or proposal summary, but they never rewrite the storyboard, mutate `<inputs>` wiring, adopt an input, launch compute, create a new node, generate media, retry a generation or promise continuity. Saving a node, generating and retrying remain separate actions under explicit compute authorization.

## Source versus compiled examples

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, write semantic `@{...}` references in `<prompt>`, and plain **unbraced** semantic addresses in `<inputs>` `target` attributes (for example `<ref role="first-frame" target="shot01#t=4.2s" />`). Never put `@{...}` braces inside a `<inputs>` target and never hand-write model-native markers such as Seedance `{{ref N}}` or MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>` in source.

The protocol owns exact target syntax; see `protocol/mentions` and `image-prompting` for choosing references, selectors and input roles.

The compiler translates source `@{...}` automatically: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image `<imageN>`, Kling `<<<image_N>>>`, Nano Banana `Image N`, and clean semantic text for Gemini Omni / Veo. Preview compile in the Inspector shows the exact translated prompt.

Never copy compiled native markers or prose back into XML source. In video prompts a bare character reference compiles to the marker plus visual description with no name; describe a character by one fixed visual anchor phrase for hair, outfit and build, reuse it verbatim across shots, then refer by pronoun or visual role (`她`, `红衣女子`), never by name.

Media models read bare names as drawable text or visual cues, so names appear only inside quoted spoken dialogue; literal-meaning nicknames or diminutives (`小X`) never appear outside dialogue, and `#name` warns outside quotes. See `workflow` reference `references/methods/promptWriting.md` and the matching format file for sentence wording.

Image, video and audio generation prompts never reference documents or sections; write needed script/storyboard content directly into the prompt. Document references belong in text generation nodes only. For previous-clip handover/continuity use `continuity` or `visual-review` when in scope; for reviewing generated frames against intended facts use `visual-review`. These are direct conditional pointers, not prerequisites.

## Literal visual language

Prompts describe only what the camera can see — shape, proportion, color, material, texture, light, pose and motion. Never write metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object should actually be in the frame; replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the concrete light, lens, material and framing they stand for. Quoted spoken dialogue is exempt.

Text encoders render figurative words literally and let associations leak into nearby subjects. See `image-prompting` section "Literal visual language" for common figurative phrases and literal rewrites.

## Local title cards

The free local `openflow-local` / `title-card` model renders a still (or a solid color) plus optional overlay text into a silent-AAC MP4 via FFmpeg, with an optional single `first-frame` background; use it for intertitles, chapter titles, time/place stamps, freeze-frame captions, photo memory shots, logo/end cards and title cards between shots in Assemble film.

`<prompt>` is the literal on-screen text with no `@{...}` references (an empty prompt draws no text). See `video-prompting` reference `references/title-card.md` for the full specification, 16-parameter table, XML example, and FFmpeg/Inspector notes.

## Delivery check

1. Save the complete prompt in its semantic file — `canvases/<canvas>/nodes/<id>.xml` for a generation recipe, or `docs/<id>.md` for a standalone prompt. Writing the node XML creates its generation card; add a `note` with the same text in `data.text` via `addCanvasNode` only when a readable canvas card is needed. The semantic file stays the source of truth.
2. Run the self-check owned by the chosen format and report it line by line with a basis: `workflow` reference `references/methods/formatRules/seedance.md` (section "Pre-handover self-check") and `references/methods/formatRules/minimaxH3.md` (section "Pre-handoff self-check"). Write "unchecked" for anything not verified; never write a vague "all passed".
   - Confirm block/key order, reference numbering, duration limits and fixed sentences, and that no analysis, revision notes or self-check lines leaked into the prompt body.
3. This prompt self-check is not a visual review of generated media: after an authorized generation run, inspect actual frames with `visual-review`, record what passed or failed, and never claim visual inspection from the prompt or metadata.
