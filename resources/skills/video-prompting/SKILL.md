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

The format rules have one owner each. Read the matching workflow-owned file before writing (load `workflow` with its relative `reference`, for example `references/methods/formatRules/seedance.md`) and do not keep a second summary in this skill:

| Model | Rule file | Covers |
|---|---|---|
| Seedance | [seedance.md](../workflow/references/methods/formatRules/seedance.md) | 13-block order, reference binding, shot markers, lens locks, capacity, multi-segment joining |
| MiniMax H3 | [minimaxH3.md](../workflow/references/methods/formatRules/minimaxH3.md) | Three-key and six-key structures, shot markers, tags, dialogue and lip sync, retention words, fixed sentences |

Use one format per film; read the matching rule file before writing. The [H3 conversion table](../workflow/references/methods/formatRules/minimaxH3.md#1-when-to-choose-h3) covers what a switch loses.

## Writing a prompt for a dependent shot

Prompt syntax is the last step. Do the few reads and visual checks the shot actually depends on, then write the sealed prompt:

1. **Recover the story the shot depends on.** For a dependent shot, find the prior story, the current and next beats, and the last relevant appearance even when it is nonadjacent. Use `getCanvas` to see same-canvas nodes, `semantic_query` to find IDs for the script, storyboard, entities, and nodes, and `read` to open the relevant files. Example: `shot12` shows Alice unlocking a drawer; `getCanvas` lists an intervening cafe-window B-roll insert `shot11`, but `semantic_query` and `read` lead back to an earlier `shot08` where Alice slipped the key into her coat pocket. The last relevant appearance is `shot08`, not the adjacent B-roll, so `shot12` opens with her right hand already in her coat pocket. When persistent or temporary states, flashbacks, or approved changes affect the shot, use the `narrative-continuity` skill; route through it for S4–S5 drafting too, not only at final review.
2. **Inspect the actual visual state.** Look at selected frames from one or more relevant adopted clips plus the actual adopted opening still for this shot with `view_reference`, as described in the `video-analysis` skill. Reuse labelled images already current in context and request only missing, stale, or ambiguous frames; never claim visual inspection from text or metadata. Match what is visible: contacts and grip, direction and velocity of motion, camera framing/axis/move, gaze and emotion, and the ending state that the next shot or continuation must assume.
3. **Reconcile intent with actual footage.** Write from a valid realized state; if adopted footage differs from the storyboard, record the actual-versus-intent conflict and decide with the user whether to match the actual state or repair it with approved compute. Do not auto-adopt a clear identity drift, extra prop, or plot mistake as canon; flag it and choose a clean handover frame or approved repair per the `shot-continuity` and `narrative-continuity` skills.
4. **Write the sealed prompt in the active format.** Restate the needed state, action, contacts, camera, light, and sound; never point at documents or document sections, and never use "continue from previous clip" or "same as above". Follow the matching format file for block or key order, limits, and fixed sentences.

Before writing, classify the shot's relationship to its predecessor — uninterrupted same-camera continuation, cut/reverse angle, or intended time skip — because they take different opening inputs, not one "match the last frame" rule. Use the `shot-continuity` skill for the adjacent-state match when that dimension is in scope, and [long-video-chaining](../long-video-chaining/SKILL.md) for the per-clip opening-role decision (a tail frame is an ordinary reference by default; a composed verified opening still, or a qualifying continuous-take handover frame, is `first-frame`) and handover wiring; if the node's actual opening input is missing or mismatched, flag the discrepancy and propose the specific correction without silently overriding an approved input.

Mechanical edits — a typo, spacing, label, or reordering a required block without changing content — skip story recovery and frame inspection. Any change to state, action, contact, camera, or shot meaning does the reads above.

Prompt-only edits and prompt-help proposals change only prompt text: they may flag an input mismatch or advise the specific correction in the allowed response or proposal summary, but they never rewrite the storyboard, mutate `<inputs>` wiring, adopt an input, launch compute, create a new node, generate media, retry a generation, or promise continuity. Saving a node, generating, and retrying remain separate actions under explicit compute authorization.

## Source versus compiled examples

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, write semantic `@{...}` references in `<prompt>`, and write plain **unbraced** semantic addresses in `<inputs>` `target` attributes (for example `<ref role="first-frame" target="shot01#t=4.2s" />`). Never put `@{...}` braces inside a `<inputs>` target, and never hand-write model-native markers such as Seedance `{{ref N}}` or MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>` in the XML source. The protocol owns exact target syntax; use the `reference-binding` skill when choosing references, selectors, and input roles for a prompt.

The compiler translates source `@{...}` references automatically: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image 2.1 `<imageN>`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. **The worked prompts below are compiled model-facing examples, not XML source.** Do not copy their native markers or compiled prose back into XML source. Preview Compilation in the Inspector shows the exact translated prompt.

In video prompts a bare character reference `@{character}` or `@{character/variant}` compiles to the model's native marker followed by the visual description with no character name; `#name` is for text prompts and quoted spoken dialogue only, and warns outside quotes. On a character's first appearance write `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase for hair, outfit and build, reuse that phrase verbatim across shots, and afterwards refer to the character by pronoun or visual role (`她`, `红衣女子`), never by name. Names appear only inside quoted spoken lines; nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.

Image, video, and audio generation prompts never reference documents or document sections; write the needed script or storyboard content directly into the prompt. Document references belong in text generation nodes only. For sentence-level wording, constants, and positive phrasing use the workflow method `promptWriting` (`workflow` reference `references/methods/promptWriting.md`). For previous-clip handover and continuity, use the `shot-continuity` or `video-analysis` skill when that dimension is in scope; for reviewing generated frames against intended facts use the `visual-review` skill. These are direct conditional pointers, not prerequisites for using this skill.

For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — read [long-video-chaining](../long-video-chaining/SKILL.md) on demand for the per-clip first-frame decision, handover frames, FL2V vs R2V physics, and `sequence` vs `first-frame` wiring; it also covers continuous shots over 15s and multi-segment long takes. A cut, reverse angle, or intended time skip does not require same-camera handover wiring; by default keep the previous tail frame as an ordinary reference with canonical portraits rather than binding `first-frame`.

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

Preview Compilation renders the model-native version; never copy native markers back into XML source.

## Worked example: one shot in both formats (compiled output)

The same five-second shot — a woman reads a letter under a doorway awning in the rain, then looks up, no dialogue — is shown below as compiled model-facing prompt text in each format, not as XML source. Replace the identifiers and reference numbers with the project's real ones. The prompts below are English equivalents; when the project content language is Chinese, write the model-facing text in Chinese with the labels and fixed sentences required by the matching rule file.

### Seedance (compiled prompt)

```text
【Scene background】Rainy night; the woman in the dark gray coat stands under the awning at the entrance of the apartment building, opening a letter. This clip must deliver: she finishes reading the letter and looks up off-screen.

【Active references】This segment has 2 references: {{ref 1}} the woman in the dark gray coat, {{ref 2}} the apartment building entrance. Image and video references control only identity, geometry and appearance; they do not control composition, cropping, camera height or angle.
{{ref 1}} — the woman in the dark gray coat reference: provides only the face, hairstyle, build and dark gray coat; camera position and action come from the prompt.
{{ref 2}} — Apartment building entrance reference: provides only the awning, door frame, steps and streetlight positions; the camera angle is not inherited — the scene image provides only "this place", not the camera.

【Shooting mode】1 shot. Starts at 0.0 s, total length 5 s.

【Spatial geography】Foreground: the three steps at the lower edge of the frame. Midground: the woman. Background: the closed apartment door and the wall. The door frame is on the left of the frame, and the awning presses down from the upper edge. The woman stands inside the awning, slightly right of center, facing the left of the frame, with no blocking. The camera is outside the awning, slightly right, facing the woman. The streetlight is behind her left shoulder, and her shadow falls beside her right foot. She is about 163 cm tall; the lower edge of the awning is about 2.2 m high, roughly 60 cm above her head, and the door frame top is about 2.1 m.

【Opening state】Shot 1: The woman is slightly right of the center of the frame, body facing the left of the frame, both hands holding an opened letter, thumb pressing the envelope flap. All subjects are in position; no one else enters frame afterwards.

【Optical lens】Lens lock: about 29° diagonal field of view, camera 2 meters from the woman, chest-up, the door frame in the background slightly softened. Lens check: 29° held, no drift.

【Camera movement】Camera fixed.

【Action timeline】
Shot 1 — (0.0–5.0 s) Camera position and composition locked. 0.6 s The woman pulls out the letter paper with her right hand; 1.8 s The letter is unfolded at chest height and her gaze scans from top to bottom; 3.4 s She reaches the end of the letter and her thumb stops; 4.2 s She looks up toward the off-screen front left of the frame, and raindrops fall from the edge of the awning.

【Lighting】Key light: the sodium streetlight behind the woman's left shoulder, about 2200K. Direction: rakes in from back left; the right side of her face is lit and the left side falls into shadow; the area under the awning is darkened. The camera is on the dark side. Background: the apartment door and wall are reduced to silhouettes. Exposure priority: expose for the bright side of the letter paper, allowing the edge of the paper to overexpose slightly. Allowed highlights: the edge of the letter paper, a line of reflection along the lower edge of the awning, and a point of light in the woman's eye. Light-to-dark ratio about 3:1.

【Physics】The letter paper is thin; its edge trembles slightly as it is pulled out, and a crease runs down the middle when unfolded; raindrops strike the awning and raise fine splashes, while the shoulders of her coat stay dry. The paper dimples slightly under her fingers.

【Audio】Room tone: the continuous mid-frequency of rain on the awning, low-frequency distant traffic. 0.6 s Letter paper friction; 3.4 s The soft sound of a thumb pressing the paper; 4.2 s The rain stays unchanged. Distance: the awning close, traffic far away. No music and no dialogue beyond on-location sync sound; keep the rain to the end.

【Positive locks】The woman always slightly right of the center of the frame · The door frame always on the left of the frame · The streetlight always behind the woman's left shoulder · The camera always outside the awning, slightly right · There is only one letter · The woman is the only person in the frame · The shoulders of her coat stay dry · Raindrops fall only from the edge of the awning · The letter paper stays white · The camera is fixed throughout · The look-up direction is always the front left of the frame · The light direction stays consistent.

Total duration about 5 s. Shot count 1. Cut count 0.
```

### MiniMax H3 (compiled prompt)

```text
subject_definitions:
<Subject 1> The woman in the dark gray coat, from <Picture 1>, preserve face shape, short black hair, body proportions and the dark gray coat; her size in frame follows detailed_description, not the reference framing.
<Subject 2> The apartment building entrance, from <Picture 2>, preserve the awning, door frame, three steps and streetlight positions; do not provide camera angle or composition.

summary:
reference generation: the same character at the same entrance, a single fixed shot, rain sound only, no dialogue.

retention_analysis:
<Subject 1>: fully_preserved — the face, hairstyle, build and dark gray coat stay unchanged in every frame.
<Subject 2>: weak_reference — only the positions of the awning, door frame, steps and streetlight are kept; camera height, angle and composition follow detailed_description.

detailed_description:
[Shot 1] Static Shot, fixed camera, eye level, about 29° diagonal field of view, camera 2 meters directly in front of the woman and slightly outside the awning, chest-up medium close-up. She is about 163 cm tall; the lower edge of the awning is about 2.2 m high, roughly 60 cm above her head, and the door frame top is about 2.1 m. The woman stands inside the awning, slightly right of the center of the frame, torso facing the left of the frame, both hands holding an opened letter at chest height. The door frame is on the left of the frame, the edge of the awning crosses the upper edge of the frame, and the steps are at the lower edge; the streetlight is behind her left shoulder and lights the right side of her face from back left. Behind her is the closed apartment door, and rain falls from the edge of the awning. 0.6 s She pulls out the letter paper with her right hand; 1.8 s She unfolds the letter at chest height and her gaze scans from top to bottom; 3.4 s Her thumb stops at the lower edge of the paper; 4.2 s She looks up toward the off-screen front left of the frame. Her lips stay closed throughout, with no dialogue. The camera does not push in, pull out or pan for the whole shot, and the face and coat always match <Subject 1>.

overall_soundscape:
The close, continuous mid-frequency of raindrops on the awning, the low frequency of distant traffic, letter paper friction at 0.6 s, and the soft press of a thumb on paper at 3.4 s. No dialogue and no other footsteps.

non_diegetic_music:
N/A
```

## Local title cards

The local title-card model renders a still image (or a solid color) plus optional overlay text into a video clip with FFmpeg. It is free, runs locally, needs no API key, and always appears with the other video models. Use it for intertitles and chapter titles, time/place stamps, freeze-frame captions, photo memory shots, logo/end cards, and title cards between shots in Assemble Film.

Node shape: a normal `<video-gen>` node with provider `openflow-local` and model `title-card`:

- `<prompt>` is the literal on-screen text, line breaks included; an empty prompt draws no text. Do not write `@{...}` references in a title-card prompt (the compiler rejects them). Entity or shot references are not rendered by this model.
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

Source examples:

```xml
<video-gen id="flashback-title" name="二十年前">
  <params provider="openflow-local" model="title-card" duration="5" look="sepia" motion="push-in" text_style="shadow" />
  <inputs>
    <ref role="first-frame" target="linxiao/default#image" />
  </inputs>
  <prompt>二十年前</prompt>
</video-gen>
```

```xml
<video-gen id="chapter-two" name="第二章">
  <params provider="openflow-local" model="title-card" duration="3" background_color="#1B1B1B" text_color="#F5E6C8" layout="center" />
  <prompt>第二章
雨夜来客</prompt>
</video-gen>
```

The Inspector shows a live preview frame at the node's aspect ratio and grouped Text, Picture, Timing, and Output controls. Rendering needs FFmpeg (with the `drawtext` filter and a CJK-capable font for Chinese text); preview and render errors explain which part is missing.

## Delivery check

1. Save the complete prompt in its semantic file — `canvases/<canvas>/nodes/<id>.xml` for a generation recipe, or `docs/<id>.md` when the prompt is a standalone document. Writing the node XML creates its generation card on the canvas; add a `note` with the same text in `data.text` via `addCanvasNode` only when a readable canvas card is needed. The semantic file stays the source of truth.
2. Run the self-check owned by the chosen format and report it line by line with a basis: [Seedance self-check](../workflow/references/methods/formatRules/seedance.md#13-pre-handover-self-check) and [H3 self-check](../workflow/references/methods/formatRules/minimaxH3.md#11-pre-handoff-self-check). Write "unchecked" for anything not verified; never write a vague "all passed".
3. Confirm the delivered prompt still follows the rule file's block or key order, reference numbering, duration limits and fixed sentences, and that no analysis, revision notes or self-check lines leaked into the prompt body.
4. This prompt self-check is not a visual review of generated media: after an authorized generation run, inspect actual frames with the `visual-review` skill, record what passed or failed, and never claim visual inspection from the prompt or metadata.
