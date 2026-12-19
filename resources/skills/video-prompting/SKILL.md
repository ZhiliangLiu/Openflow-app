---
name: video-prompting
description: 'Model-specific video prompt syntax and structural constraints for Seedance and MiniMax H3 generation nodes.'
metadata:
  version: "3.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Rule sources

The format rules have one owner each. Read the matching file before writing and do not keep a second summary in this skill:

| Model | Rule file | Covers |
|---|---|---|
| Seedance | [seedance.md](../workflow/references/methods/formatRules/seedance.md) | 13-block order, reference binding, shot markers, lens locks, capacity, multi-segment joining |
| MiniMax H3 | [minimaxH3.md](../workflow/references/methods/formatRules/minimaxH3.md) | Three-key and six-key structures, shot markers, tags, dialogue and lip sync, retention words, fixed sentences |

Use one format per film; read the matching rule file before writing. The [H3 conversion table](../workflow/references/methods/formatRules/minimaxH3.md#1-when-to-choose-h3) covers what a switch loses.

## Source versus compiled examples

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, write semantic `@{...}` references in `<prompt>`, and write plain **unbraced** semantic addresses in `<inputs>` `target` attributes (for example `<ref role="first-frame" target="shot01#t=4.2s" />`). Never put `@{...}` braces inside a `<inputs>` target, and never hand-write model-native markers such as Seedance `{{ref N}}` or MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>` in the XML source. The protocol owns exact target syntax; load `read_skill reference-binding` when choosing references, selectors, and input roles for a prompt.

The compiler translates source `@{...}` references automatically: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image 2.1 `<imageN>`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. **The worked prompts below are compiled model-facing examples, not XML source.** Do not copy their native markers or compiled prose back into XML source. Preview Compilation in the Inspector shows the exact translated prompt.

Image, video, and audio generation prompts never reference documents or document sections; write the needed script or storyboard content directly into the prompt. Document references belong in text generation nodes only. For sentence-level wording, constants, and positive phrasing use the workflow method `promptWriting` (`workflow` reference `references/methods/promptWriting.md`). For previous-clip handover and continuity, load `read_skill shot-continuity` or `read_skill video-analysis` conditionally; for reviewing generated frames against intended facts use `read_skill visual-review`. These are direct conditional pointers, not prerequisites for using this skill.

For continuous shots over 15s or multi-segment long takes, read [long-video-chaining](../long-video-chaining/SKILL.md) for handover frames, FL2V vs R2V physics, and `sequence` vs `first-frame` wiring.

## Worked example: one shot in both formats (compiled output)

The same five-second shot — a woman reads a letter under a doorway awning in the rain, then looks up, no dialogue — is shown below as compiled model-facing prompt text in each format, not as XML source. Replace the identifiers and reference numbers with the project's real ones. The prompts below are English equivalents; when the project content language is Chinese, write the model-facing text in Chinese with the labels and fixed sentences required by the matching rule file.

### Seedance (compiled prompt)

```text
【Scene background】Rainy night; Xiao Zhou stands under the awning at the entrance of the apartment building, opening a letter. This clip must deliver: she finishes reading the letter and looks up off-screen.

【Active references】This segment has 2 references: {{ref 1}} Xiao Zhou, {{ref 2}} the apartment building entrance. Image and video references control only identity, geometry and appearance; they do not control composition, cropping, camera height or angle.
{{ref 1}} — Xiao Zhou reference: provides only the face, hairstyle, build and dark gray coat; camera position and action come from the prompt.
{{ref 2}} — Apartment building entrance reference: provides only the awning, door frame, steps and streetlight positions; the camera angle is not inherited — the scene image provides only "this place", not the camera.

【Shooting mode】1 shot. Starts at 0.0 s, total length 5 s.

【Spatial geography】Foreground: the three steps at the lower edge of the frame. Midground: Xiao Zhou. Background: the closed apartment door and the wall. The door frame is on the left of the frame, and the awning presses down from the upper edge. Xiao Zhou stands inside the awning, slightly right of center, facing the left of the frame, with no blocking. The camera is outside the awning, slightly right, facing Xiao Zhou. The streetlight is behind her left shoulder, and her shadow falls beside her right foot. Xiao Zhou is about 163 cm tall; the lower edge of the awning is about 2.2 m high, roughly 60 cm above her head, and the door frame top is about 2.1 m.

【Opening state】Shot 1: Xiao Zhou is slightly right of the center of the frame, body facing the left of the frame, both hands holding an opened letter, thumb pressing the envelope flap. All subjects are in position; no one else enters frame afterwards.

【Optical lens】Lens lock: about 29° diagonal field of view, camera 2 meters from Xiao Zhou, chest-up, the door frame in the background slightly softened. Lens check: 29° held, no drift.

【Camera movement】Camera fixed.

【Action timeline】
Shot 1 — (0.0–5.0 s) Camera position and composition locked. 0.6 s Xiao Zhou pulls out the letter paper with her right hand; 1.8 s The letter is unfolded at chest height and her gaze scans from top to bottom; 3.4 s She reaches the end of the letter and her thumb stops; 4.2 s She looks up toward the off-screen front left of the frame, and raindrops fall from the edge of the awning.

【Lighting】Key light: the sodium streetlight behind Xiao Zhou's left shoulder, about 2200K. Direction: rakes in from back left; the right side of her face is lit and the left side falls into shadow; the area under the awning is darkened. The camera is on the dark side. Background: the apartment door and wall are reduced to silhouettes. Exposure priority: expose for the bright side of the letter paper, allowing the edge of the paper to overexpose slightly. Allowed highlights: the edge of the letter paper, a line of reflection along the lower edge of the awning, and a point of light in Xiao Zhou's eye. Light-to-dark ratio about 3:1.

【Physics】The letter paper is thin; its edge trembles slightly as it is pulled out, and a crease runs down the middle when unfolded; raindrops strike the awning and raise fine splashes, while the shoulders of her coat stay dry. The paper dimples slightly under her fingers.

【Audio】Room tone: the continuous mid-frequency of rain on the awning, low-frequency distant traffic. 0.6 s Letter paper friction; 3.4 s The soft sound of a thumb pressing the paper; 4.2 s The rain stays unchanged. Distance: the awning close, traffic far away. No music and no dialogue beyond on-location sync sound; keep the rain to the end.

【Positive locks】Xiao Zhou always slightly right of the center of the frame · The door frame always on the left of the frame · The streetlight always behind Xiao Zhou's left shoulder · The camera always outside the awning, slightly right · There is only one letter · Xiao Zhou is the only person in the frame · The shoulders of her coat stay dry · Raindrops fall only from the edge of the awning · The letter paper stays white · The camera is fixed throughout · The look-up direction is always the front left of the frame · The light direction stays consistent.

Total duration about 5 s. Shot count 1. Cut count 0.
```

### MiniMax H3 (compiled prompt)

```text
subject_definitions:
<Subject 1> Xiao Zhou, from <Picture 1>, preserve face shape, short black hair, body proportions and the dark gray coat; her size in frame follows detailed_description, not the reference framing.
<Subject 2> The apartment building entrance, from <Picture 2>, preserve the awning, door frame, three steps and streetlight positions; do not provide camera angle or composition.

summary:
reference generation: the same character at the same entrance, a single fixed shot, rain sound only, no dialogue.

retention_analysis:
<Subject 1>: fully_preserved — the face, hairstyle, build and dark gray coat stay unchanged in every frame.
<Subject 2>: weak_reference — only the positions of the awning, door frame, steps and streetlight are kept; camera height, angle and composition follow detailed_description.

detailed_description:
[Shot 1] Static Shot, fixed camera, eye level, about 29° diagonal field of view, camera 2 meters directly in front of Xiao Zhou and slightly outside the awning, chest-up medium close-up. Xiao Zhou is about 163 cm tall; the lower edge of the awning is about 2.2 m high, roughly 60 cm above her head, and the door frame top is about 2.1 m. Xiao Zhou stands inside the awning, slightly right of the center of the frame, torso facing the left of the frame, both hands holding an opened letter at chest height. The door frame is on the left of the frame, the edge of the awning crosses the upper edge of the frame, and the steps are at the lower edge; the streetlight is behind her left shoulder and lights the right side of her face from back left. Behind her is the closed apartment door, and rain falls from the edge of the awning. 0.6 s She pulls out the letter paper with her right hand; 1.8 s She unfolds the letter at chest height and her gaze scans from top to bottom; 3.4 s Her thumb stops at the lower edge of the paper; 4.2 s She looks up toward the off-screen front left of the frame. Her lips stay closed throughout, with no dialogue. The camera does not push in, pull out or pan for the whole shot, and the face and coat always match <Subject 1>.

overall_soundscape:
The close, continuous mid-frequency of raindrops on the awning, the low frequency of distant traffic, letter paper friction at 0.6 s, and the soft press of a thumb on paper at 3.4 s. No dialogue and no other footsteps.

non_diegetic_music:
N/A
```

## Delivery check

1. Save the complete prompt in its semantic file — `canvases/<canvas>/nodes/<id>.xml` for a generation recipe, or `docs/<id>.md` when the prompt is a standalone document. Writing the node XML creates its generation card on the canvas; add a `note` with the same text in `data.text` via `addCanvasNode` only when a readable canvas card is needed. The semantic file stays the source of truth.
2. Run the self-check owned by the chosen format and report it line by line with a basis: [Seedance self-check](../workflow/references/methods/formatRules/seedance.md#13-pre-handover-self-check) and [H3 self-check](../workflow/references/methods/formatRules/minimaxH3.md#11-pre-handoff-self-check). Write "unchecked" for anything not verified; never write a vague "all passed".
3. Confirm the delivered prompt still follows the rule file's block or key order, reference numbering, duration limits and fixed sentences, and that no analysis, revision notes or self-check lines leaked into the prompt body.
4. This prompt self-check is not a visual review of generated media: after an authorized generation run, inspect actual frames with `read_skill visual-review`, record what passed or failed, and never claim visual inspection from the prompt or metadata.
