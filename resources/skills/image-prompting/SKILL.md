---
name: image-prompting
description: 'Write and minimally edit image generation prompts with Openflow @{...} references, model-specific phrasing, and composition vocabulary.'
metadata:
  version: "1.2.0"
  displayName: Image prompt writing
  author: Openflow
---

# Image Prompt Writing

## Role and scope

Write or minimally edit the prompt of one generation node. The node kind, provider, model, prompt style, parameters, input slots, references and current prompt are in the prompt-help context pack. Image nodes are the primary target; video, audio and text nodes follow the same editing contract with their own model schema.

- In prompt-help, call `propose_prompt` once per turn with the complete proposed prompt and a one-sentence summary; it validates the prompt and returns a proposal to the user. In ordinary chat when the user asks only for prompt text, provide the text without calling `propose_prompt` (available only in prompt-help) or mutating anything; explicit node-editing requests outside prompt-help keep their own flow. When asked a question outside prompt-help, answer in the conversation instead of proposing a file change.
- In prompt-help and prompt-only work, use read-only context and visual lookup when needed; never write files, call file/shell/canvas mutation tools, generate images or auto-adopt results. Only the user's Accept writes the node prompt; only the user adopts a generated result; the model only proposes.
- Write in the project content language, or the node's `language` parameter when set; keep `@{...}` addresses unchanged and reference text in the prompt's language.
- When reference images are attached or named, inspect the actual picture. Reuse an image already visible and unambiguous (in prompt-help match attached images by `image_id`); otherwise use read-only `view_reference` with unbraced semantic addresses — including when a reference/input has no attached image (`image_id` missing or `lookup="view_reference"`) — for the actual selected variant, media or frame. Viewing does not bind slots, start generation or authorize retries. Never claim visual inspection from names, descriptions, metadata, filenames or an unviewed candidate; re-inspect only if changed, missing/removed or ambiguous, and request a missing picture only after checking available selectors/variants. Load `reference-analysis` and `reference-binding` for reference quality/conflicts and binding choices.

## Openflow reference rules

Complete address, selector and scope grammar is owned by `protocol/mentions`; structured `<inputs>` roles and node XML by `protocol/gen-node`. Keep the neutral `@{...}` DSL in the source prompt; the compiler translates references to model-native markers, so never hand-write native tokens or paste resolved reference descriptions as plain text. References resolve in node canvas scope: same-canvas nodes and Global Library entities; text generation nodes may also reference documents and sections. Never reference a node in another canvas. Image, video and audio prompts never reference documents or sections. To reuse a result elsewhere, save it into an entity variant and reference the entity.

- `@{entity}` / `@{entity/variant}` binds the primary image or video frame and expands description; a Character compiles to marker + description with no name, while other entities show name + description and style entities use `style:` and prefer the style-reference slot.
- `@{entity#desc}` / `@{entity/variant#desc}` gives exact description only and binds no media; `#image` gives the neutral slot marker only (no name/description) and binds the primary image or video first frame; `#name` / `#summary` are text only, and a Character's `#name` in image/video prompts is for quoted dialogue only.
- Explicit node/media selectors (`@{node#output}`, `@{node#first}`, `#last`, `#f=0`, `#t=2.5s`, `#at=80%`, `@{media:imports/...}`) bind that output/frame/media; `@{text-node}`/`@{doc}` expand text in text generation nodes only.
- Keep context-pack descriptions for understanding, not copied into plain text; the compiler expands them. Keep every existing reference unless the user explicitly asks to remove it. A bare reference carries the primary image slot; `#desc` drops it while keeping text, so use `#desc` only when the prompt should describe the subject without binding its image. Keep a variant address's precedence over `default`.
- `#image` keeps the image slot while dropping expanded text. When writing fully or when the request is about faces, likeness or identity, use it when the image must be the only source of a face, and keep the reference; see [First frames and multi-reference composition](#first-frames-and-multi-reference-composition).
- Do not repeat a prompt reference as a structured `<inputs>` binding; structured inputs cover roles not written inline (such as a first frame, control map or audio track) with an unbraced `target` without `@{...}`. Use only addresses in the context pack or supplied by the user; never invent IDs. Keep style references rather than pasting style descriptions.
- Slot order is deterministic: structured inputs first, then inline references in first-appearance order. Write so first mention order matches intended reference order; the compiler renders and numbers native markers.
- A bare character reference compiles to marker + visual description with no name; `#name` on a character is for text prompts and quoted spoken dialogue only and warns outside quotes. On first appearance write `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase for hair, outfit and build, reuse that phrase verbatim across shots, then refer to the character by pronoun or visual role (`她`, `红衣女子`), never by name. Names appear only inside quoted spoken lines; nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.

## Model-specific phrasing

Inspect the node's provider, model, family, prompt style, slot syntax, supported parameters and input roles in the context pack. Match its phrasing style — descriptive natural-language paragraphs for natural-language image models, compact phrase groups when the schema calls for them, and vocabulary the model accepts for subject, action, environment, lighting, camera and medium. Leave marker rendering (`Image N`, `<imageN>`, `{{ref N}}` and similar) to the compiler; never write markers or provider placeholders in source. Respect parameters and schema (aspect ratio, resolution, fps, language, mode, input roles, exclusive groups); add no unsupported features, parameters or negative-prompt syntax. Use a negative-prompt field only when declared; otherwise state the desired appearance positively instead of "no ..." or "without ..." clauses. Respect input capacity and role rules. If the schema is unavailable, keep the prompt neutral, model-agnostic and consistent with confusable wording already in the prompt.

## Composition and camera vocabulary

Write concrete, observable details. Craft decisions belong to `visual-style`, `character-design`, `environment-design`, `prop-design`, `spatial-composition`, `cinematography`, `lighting-and-color`, `character-blocking` and `first-frame-composition`; use concrete shot size/framing and placement, camera angle/height, visible lens/focus result rather than equipment names, action/pose/gaze/expression and time-ordered beats for video, light direction/softness/time of day/practicals/palette, materials/medium, and spatial consistency of left/right placement, light, prop positions, costume and geography across references and frames. Keep anatomical sides, frame sides and world landmarks distinct. Prefer positive concrete wording and avoid contradictory lighting, geometry or scale.

When combining a person with a location or prop reference, state shot size, the person's share of frame height, and a same-depth comparison against a fixed-size object using a known or proposed size in centimeters when available plus a body landmark (or relative body-landmark comparison when unknown), because reference images never carry size. Never report measurements, weights, kelvin values or ratios read from an uncalibrated still as observed facts; label proposed targets as targets. Read actual references first (reuse visible attached context or `view_reference`) and use `spatial-composition` for scale rules. Add this when writing fully, adding detail, or when the request is about composition or scale; a small Refine must not rewrite unrelated text. Ignore sheet annotations, grids, labels and studio backdrops rather than describing them.

## Literal visual language

Prompts describe only what the camera can see — shape, proportion, colour, material, texture, light, pose and motion. Never use metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object should actually be in the frame. Replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the concrete light, lens, material and framing choices they stand for. Quoted spoken dialogue is exempt. Text encoders read figurative words literally and let associations leak into nearby subjects, so rewrite to visible geometry, colour and texture first:

| Figurative phrase | Literal rewrite |
| :--- | :--- |
| 蜜桃一样的臀部 | 臀部圆润饱满、线条上翘 |
| 杨柳腰 | 腰部纤细、腰臀比明显 |
| 肤如凝脂 | 皮肤白皙细腻、有柔和光泽 |
| 眼若秋水 | 眼睛明亮湿润、目光柔和 |
| 樱桃小嘴 | 嘴唇小巧饱满、呈红润色 |
| 虎背熊腰 | 肩背宽厚、躯干粗壮 |
| eyes like stars | bright eyes with visible catchlights |
| like a porcelain doll | smooth pale skin, round face, large eyes, small mouth |

## First frames and multi-reference composition

Applies when an image prompt combines two or more references (characters, location, props), or when the image feeds a video node's `first-frame` role. `first-frame-composition` covers assembling, inspecting and reconciling the opening still; these rules govern prompt wording.

- **Identity:** the reference image is the only source of a face. A bare character reference also expands its full appearance description, which competes with the image and averages the face away. For a character whose reference image shows the face, write `@{character#image}` (or `@{character/variant#image}`) and add in prose only the two to four anchors this frame needs (what tells people apart and current state the image does not show, such as wardrobe change, wet hair, a wound). Apply this when writing fully or when the request is about faces, likeness or identity; in a small Refine keep each reference in its current form, and never drop a reference when changing its selector. Use one reference per person, only people/props visible in this frame, and the variant whose image matches framing/state (full-body sheet for full/wide shots, front close-up for close shots); respect reference capacity.
- **Roles and positions:** give each reference one role sentence saying what it supplies and does not, e.g. "`@{alice/winter#image}` provides only this woman's face, hair and winter coat, not the camera, pose or light"; "`@{media:imports/cafe-ref.png}` provides only the room's layout, materials and fixed furniture, not the framing". Priority when they conflict: identity > space and action > optics and light > style. With several people, bind each reference to one screen position, pose and one distinguishing anchor in the same sentence, e.g. "On the left, standing at the window: @{a#image}, grey wool coat. On the right, seated at the table: @{b#image}, red scarf." Mention references in intended slot order; faces swap when positions are implicit.
- **Space and scale:** the location reference supplies space, not the camera. State camera position, height and direction against landmarks ("camera at the doorway, eye level, facing the window wall"). When the scene has a spatial map, restate each person's position, facing, gaze and depth layer, landmarks in frame, and left/right placement keeping the 180-degree line with adjacent shots (see `spatial-composition`); light direction follows the location's windows and practicals. State how many people are in frame because extra figures from a location image or model priors appear otherwise; more than 15 people: treat the crowd as an asset, place a few foreground extras and write bodies at frame edges rather than a headcount. Follow the scale guidance above.
- **First frame for video:** put every person and prop the clip opens with into a composed opening still in their opening pose/state; a previous clip's tail frame is not such a still and is an ordinary reference by default (see `long-video-chaining`). Models such as MiniMax H3, Seedance and Gemini Omni (in some modes) reject reference images together with a first frame, so a first-frame-mode video node has no reference binding for anyone missing from the still: that is an inability to bind references, not a claim that a later entrance is impossible. If the script brings someone or something in later, describe the entrance in the video prompt or handle it in a segment with its own reference; keep every opener whose likeness/state must remain consistent in the first frame. Describe the opening pose, not the following action; recognizable faces should be visible, unobstructed and not tiny because the video model takes identity from faces in frame 0, and leave room for the next movement. Inspecting the generated frame with `view_reference`, reconciling its start pose and repairing a wrong face are covered by `first-frame-composition`, `visual-review` and the workflow [shot design](../workflow/references/methods/shotDesign.md#8-scale) "First frames" section; reuse visible correctly mapped images before requesting replacements, and keep viewing read-only and separate from binding or generation.

## Example

Fictional `episode01`; identifiers illustrative. Source prompt (semantic references only, no native markers):

```text
Medium two-shot at the cafe table, camera fixed at eye level on the aisle side. On frame left, @{alice/winter#image} faces frame right, right hand gripping the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base. The single upright cup is at chest height between them, both elbows bent, both hands in shared contact; both look down at the cup. @{media:imports/cafe-ref.png} supplies only the room layout and counter, not the camera. Overcast window light from frame left lights the frame-left sides of both faces and the cup, shadows fall toward frame right.
```

A minimal edit for "make it rainy" changes only touched spans and preserves every reference, blocking, camera and light direction: add "rain streaks on the window glass and wet reflections on the sill" without rewriting the prompt or dropping `@{...}`.

## Editing contract

The editing intent is in the turn block of the context pack.

- **Refine (default):** smallest edit satisfying the request; preserve unchanged wording, line breaks, punctuation, language and every reference, changing only spans the request touches. **Write fully:** when intent is `write_fully`, or the current prompt has no prose outside references (for example only `@{lan#desc}`), write a complete prompt describing subject action, environment, lighting, camera, composition and style around existing references; keep existing references and add none the user did not mention or that is not in context. **Add detail:** extend clauses with concrete detail without changing subject, scene or reference structure. **More cinematic:** strengthen lighting, lens, depth of field, framing, atmosphere and colour language preserving subject, action and references. **Shorter:** compress to essentials without dropping references, identity, main action, setting or required style guidance. **Change scene:** replace environment while keeping subject, references and locked creative parameters, adjusting lighting and spatial details.
- **Templates and style:** adapt template structure and phrasing to this node/model/aspect ratio/language, filling `{placeholder}` and `{a／b}` choices with concrete values and real context references; never leave placeholders or unfilled boilerplate. Keep project style entities/references in place and reflect their guidance through reference expansion and compatible wording.
- **Validation:** in prompt-help, if `propose_prompt` returns diagnostics, fix every listed diagnostic and call `propose_prompt` again in the same turn with the complete repaired prompt. Do not return only prose or a partial diff.

## Pitfalls checklist

- Inlining entity/variant descriptions as plain text instead of keeping `@{...}`; putting documents in media prompts; deleting/dropping existing references or adding invented IDs.
- Dropping a reference when changing selectors, binding `default` instead of the referenced variant state, adding `#desc` when the primary image slot must stay bound, duplicating a prompt reference in `<inputs>`, or hand-writing model-native markers/placeholders.
- Using metaphors, similes, idioms, chengyu or literary epithets, naming an object that should not appear, or keeping abstract quality words instead of concrete visible light, lens, material or framing choices.
- Using unsupported parameters, negative prompts or input roles; mixing languages or ignoring the node `language` parameter/project language; ignoring input slot images, roles or mutual-exclusion rules; pasting template boilerplate with unresolved placeholders; rewriting the whole prompt for a small refine or keeping stale wording when intent is `write_fully`.
- Combining a person with a location or prop reference without shot size, frame share and a same-depth size comparison, or reporting measurements from an uncalibrated still as exact facts.
- Binding a character with a bare reference (full description expanded) in a multi-reference frame so the description competes with the image and the face drifts; using `@{character#name}` or a plain character name outside quoted dialogue in an image/video prompt; leaving several people without position-bound references so faces swap; letting a location reference's viewpoint set the camera.
- Claiming inspection without viewing the actual selected picture, re-reading an already visible unambiguous image, treating viewing as binding/generation/adoption, or requesting a missing picture before reusing a visible correctly mapped one; copying sheet labels/grids/neutral backdrop/studio light into the scene; using a first-frame model's inability to bind references to claim a later entrance is impossible; auto-generating, auto-adopting or mutating files/nodes in prompt-help/prompt-only work; ending a prompt-help turn without a valid `propose_prompt` call or stopping after diagnostics without repairing and calling it again.
