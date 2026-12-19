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

- In a prompt-help session, call `propose_prompt` once per turn with the complete proposed prompt and a one-sentence summary. The tool validates the prompt and returns a proposal to the user.
- In ordinary chat, when the user asks only for prompt text, provide the prompt text in the conversation without calling `propose_prompt` (available only in prompt-help) or mutating anything; explicit node-editing requests outside prompt-help keep their own flow.
- In prompt-help and prompt-only work, use read-only context and visual lookup when needed; never write files, call file/shell/canvas mutation tools, generate images, or auto-adopt results.
- In prompt-help, the user decides. Only the user's Accept writes the node prompt; only the user adopts a generated result; the model only proposes.
- Write the prompt in the project content language, or in the node's `language` parameter when one is set. Keep `@{...}` addresses unchanged and keep reference text in the prompt's language.
- When the user asks a question outside a prompt-help session, answer in the conversation instead of proposing a file change.
- When reference images are attached or named, inspect the actual picture. Reuse an image already visible and unambiguous (in prompt-help, match attached images by `image_id`); otherwise use read-only `view_reference` with unbraced semantic addresses — including when a reference or input has no attached image (`image_id` missing or `lookup="view_reference"`) — to inspect the actual selected variant, media or frame. Viewing does not bind slots, start generation, or authorize retries. Never claim visual inspection from names, descriptions, metadata, filenames or an unviewed candidate; re-inspect only if the image changed, is missing/was removed, or is ambiguous. Request a missing picture only after checking available selectors/variants. For reference quality/conflicts and binding choices, load `reference-analysis` and `reference-binding`.

## Openflow reference rules

Complete address, selector and scope grammar is owned by `protocol/mentions`; structured `<inputs>` roles and node XML are owned by `protocol/gen-node`. Keep the neutral `@{...}` DSL in the source prompt. The compiler translates references into model-native markers; never hand-write native tokens or paste resolved reference descriptions as plain text. References resolve in the node's canvas scope: same-canvas nodes and Global Library entities; text generation nodes may also reference documents and sections. Never reference a node in another canvas. Image, video, and audio prompts never reference documents or document sections. To reuse a result elsewhere, save it into an entity variant and reference the entity.

| Form | Prompt text | Media binding |
|---|---|---|
| `@{entity}` or `@{entity/default}` | Image/video Character: native slot marker + description, no name; other entities: display name followed by description | Binds the default variant's primary image or video frame in image and video generation; style entities use `style:` and prefer the style-reference slot |
| `@{entity/variant}` | Character: slot marker + variant description, no name; other entities: variant name followed by description | Binds the referenced variant's primary media |
| `@{entity#desc}`, `@{entity/variant#desc}` | Exact description only | Binds no image slot |
| `@{entity#image}`, `@{entity/variant#image}` | Neutral slot marker only, no name or description | Binds the primary image (a video's first frame) |
| `@{entity#name}`, `@{entity#summary}` | Exact name or summary; a character's `#name` in image/video prompts is for quoted dialogue only | Binds no media |
| `@{node}` on an upstream image, video or audio generation node | Display name | Binds the adopted output as the matching slot (image, video, audio or voice) when the model accepts it |
| `@{text-node}` or `@{text-node#output}` | Expands the adopted text output | Binds no media |
| `@{node#name}` | Exact display name only | Binds no media |
| `@{node#output}` on an image, video or audio node, `@{node#image}`, `@{node#first}`, `@{node#last}`, `@{node#t=...}`, `@{node#f=...}`, `@{node#at=...}` | Replaces the reference with the neutral slot token for the explicit output or frame | Binds the explicit output or frame |
| `@{doc}` or `@{doc/section}` (text generation nodes only) | Expands the document or section body; references inside expand as names without binding slots. Never use in image, video, or audio prompts. | Binds no media |
| `@{media:imports/...}`, `@{media:outputs/...}` | Replaces the reference with the neutral slot token for the media | Binds the media path directly; image and video frame selectors apply |

Rules that follow from the table:

- Use the descriptions in the context pack to understand who and what is referenced, then write composition, action and lighting around the reference without copying the description into plain text. The compiler expands the description itself.
- In image and video prompts a bare character reference compiles to the model's native slot marker followed by the visual description with no name; `#name` on a character is for text prompts and quoted spoken dialogue only, and warns outside quotes. For a character's first appearance, write `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase for hair, outfit and build, reuse that phrase verbatim across shots, and afterwards refer to the character by pronoun or visual role (`她`, `红衣女子`), never by name. Names appear only inside quoted spoken lines; nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.
- Keep every existing reference unless the user explicitly asks to remove it. A bare entity reference carries the primary image slot; choosing `#desc` drops that slot while keeping the description text, so use `#desc` only when the prompt should describe the subject without binding its image. When the address names a variant, keep that variant address; its state takes precedence over `default`.
- `#image` keeps the image slot while dropping the expanded text. When writing fully or when the request is about faces, likeness or identity, use it when the image must be the only source of a face and keep the reference; see [First frames and multi-reference composition](#first-frames-and-multi-reference-composition).
- Do not repeat a prompt reference as a structured `<inputs>` binding. Structured inputs are for roles that are not written inline, such as a first frame, control map or audio track; their `target` is an unbraced address without `@{...}`. The `reference-binding` skill explains form and role choices.
- Use only addresses present in the context pack or supplied by the user. Do not invent entity, variant, node, document or media IDs.
- Style entities expand with `style:` and the model's style-reference preference. Keep style references instead of pasting style descriptions.
- Slot order is deterministic: structured inputs come first, then inline references in first-appearance order in the prompt. When the model has a native marker order, the compiler renders and numbers the markers; write the prompt so first mention order matches the intended reference order.

## Model-specific phrasing

Inspect the node's provider, model, family, prompt style, slot syntax, supported parameters and input roles in the context pack before writing.

- Match the model's phrasing style: descriptive natural-language paragraphs for natural-language image models, compact phrase groups when the schema calls for them, and the vocabulary the model accepts for subject, action, environment, lighting, camera and medium.
- Leave marker rendering (`Image N`, `<imageN>`, `{{ref N}}` and similar) to the compiler. Never write markers or provider-specific placeholders in the source prompt.
- Respect the node parameters and schema: aspect ratio, resolution, fps for video, language, mode, input roles and exclusive role groups. Do not add parameters, features or negative-prompt syntax the schema does not declare.
- Use the negative-prompt field only when the schema declares support. In models without a negative prompt, state the desired appearance and content positively in the main prompt instead of writing "no ..." or "without ..." clauses.
- Respect the model's input capacity and role rules; do not propose a prompt that implies more references than the schema allows.
- If the schema is unavailable, keep the prompt neutral and model-agnostic and follow the confusable wording already present in the current prompt.

## Composition and camera vocabulary

Write concrete, observable details. Craft decisions belong to the standalone skills (`visual-style`, `character-design`, `environment-design`, `prop-design`, `spatial-composition`, `cinematography`, `lighting-and-color`, `character-blocking`, `first-frame-composition`); use this list for prompt wording:

- **Shot size and framing**: extreme wide, wide, establishing, full, medium, medium close-up, close-up, extreme close-up, insert; subject placement, rule of thirds, centered symmetry, foreground/midground/background layers, negative space, headroom and look room.
- **Camera angle and height**: eye-level, low angle, high angle, overhead, bird's-eye, dutch tilt, over-the-shoulder, point of view.
- **Lens and focus**: wide-angle, standard, telephoto, macro; shallow or deep depth of field, bokeh, focus plane, perspective compression or expansion.
- **Action and pose**: concrete pose, gesture, gaze and expression; for video or sequences, time-ordered action beats from opening to closing state.
- **Lighting and color**: key, fill and rim light direction; soft or hard light; time of day; practical sources; color temperature; palette, contrast and saturation.
- **Material and medium**: surfaces, textures, weather, rendering or photographic medium, film grain, painterly or illustrative treatment when it fits the style.
- **Spatial consistency**: keep left/right placement, light direction, prop positions, costume and geography consistent across references, variants and input frames; keep anatomical sides, frame sides and world landmarks distinct.
- **Scale**: when the prompt combines a person with a location or prop reference, state shot size, the person's share of the frame height, and a same-depth comparison against a fixed-size object using a known or proposed size in centimeters when available plus a body landmark (or a relative body-landmark comparison when size is unknown), because reference images never carry size. Never report measurements, weights, kelvin values or ratios read from an uncalibrated still as observed facts; label proposed design targets as targets. Read the actual reference images first (reuse visible attached context or `view_reference`) and follow the workflow [shot design](../workflow/references/methods/shotDesign.md#8-scale) for the scale rules and real-size table. Add this wording when writing fully, adding detail, or when the user's request is about composition or scale; a small Refine must still not rewrite unrelated text.

Prefer positive, concrete wording. Replace negations with the desired state ("clear sky" instead of "no clouds") unless the model has a negative prompt. Avoid contradictory lighting, geometry or scale, and keep continuity with the referenced variant and default variant descriptions, the first or last input frame, and the style entities. Ignore sheet annotations, grids, labels and studio backdrops rather than describing them.

## Literal visual language

Image and video prompts describe only what the camera can see — shape, proportion, colour, material, texture, light, pose and motion. Never use metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object should actually be in the frame. Replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the concrete light, lens, material and framing choices they stand for. Quoted spoken dialogue is exempt. Text encoders read figurative words literally and let their associations leak into nearby subjects, so rewrite to visible geometry, colour and texture first:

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

Applies when an image prompt combines two or more references (characters, location, props), or when the image feeds a video node's `first-frame` role. The `first-frame-composition` skill covers assembling, inspecting and reconciling the opening still; the rules here govern prompt wording.

**Identity**

- The reference image is the only source of a face. A bare character reference also expands its full appearance description, which competes with the image and averages the face away. For a character whose reference image shows the face, write `@{character#image}` (or `@{character/variant#image}`) and add in prose only the two to four anchors this frame needs: what tells people apart, and the current state the image does not show (wardrobe change, wet hair, a wound).
- Apply this when writing fully, or when the user's request is about faces, likeness or identity. In a small Refine keep each reference in its current form. Changing the selector keeps the reference; never drop it.
- One reference per person, and only the people and props visible in this frame. Pick the variant whose image matches the framing and state: a full-body sheet for full or wide shots, a front close-up for close shots. Respect the model's reference capacity.
- Give each reference one role sentence saying what it supplies and what it does not, e.g. "`@{alice/winter#image}` provides only this woman's face, hair and winter coat, not the camera, pose or light"; "`@{media:imports/cafe-ref.png}` provides only the room's layout, materials and fixed furniture, not the framing". Priority when they conflict: identity > space and action > optics and light > style (see workflow [asset design](../workflow/references/methods/assetDesign.md#5-reference-responsibilities-and-priority), section 5).
- Several people: bind each reference to one screen position, pose and one distinguishing anchor in the same sentence, e.g. "On the left, standing at the window: @{a#image}, grey wool coat. On the right, seated at the table: @{b#image}, red scarf." Mention references in the intended slot order. Faces swap between characters when positions are left implicit.

**Space**

- The location reference supplies the space, not the camera. State camera position, height and direction against the location's landmarks ("camera at the doorway, eye level, facing the window wall").
- When the scene has a spatial map, restate the facts that apply to this frame: each person's position, facing, gaze and depth layer (foreground, midground, background), the landmarks in frame, and left/right placement that keeps the 180-degree line with adjacent shots (see workflow [shot design](../workflow/references/methods/shotDesign.md#5-spatial-map-before-storyboard), section 5). Light direction follows the location's windows and practicals.
- State how many people are in frame; extra figures from a location image or the model's priors appear otherwise. For a crowd of more than 15 people, follow the crowd rule in the workflow [shot design](../workflow/references/methods/shotDesign.md#8-scale), section 8.

**Scale**

- Follow the Scale bullet above.

**First frame for video**

- Put every person and prop the clip opens with into a composed opening still, in their opening pose and state; a previous clip's tail frame is not such a still and is an ordinary reference by default (see `long-video-chaining`). Models such as MiniMax H3, Seedance and Gemini Omni (in some modes) reject reference images together with a first frame, so a first-frame-mode video node has no reference binding for anyone missing from the still: that is an inability to bind references, not a claim that a later entrance is impossible. If the script brings someone or something in later, describe the entrance in the video prompt or handle it in a segment with its own reference; keep every opener whose likeness/state must remain consistent in the first frame.
- Describe the opening pose, not the action that follows. Faces the clip must keep recognizable should be visible, unobstructed and not tiny; the video model takes identity from the faces it can see in frame 0. Leave room in the frame for the next movement.
- Inspecting the generated frame with `view_reference`, reconciling its start pose and repairing a wrong face are covered by `first-frame-composition`, `visual-review` and the workflow [shot design](../workflow/references/methods/shotDesign.md#8-scale) "First frames" section; reuse visible correctly mapped images before requesting replacements, and keep viewing read-only and separate from binding or generation.

## Example

Fictional `episode01`; identifiers are illustrative. Source prompt (semantic references only, no native markers):

```text
Medium two-shot at the cafe table, camera fixed at eye level on the aisle side. On frame left, @{alice/winter#image} faces frame right, right hand gripping the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base. The single upright cup is at chest height between them, both elbows bent, both hands in shared contact; both look down at the cup. @{media:imports/cafe-ref.png} supplies only the room layout and counter, not the camera. Overcast window light from frame left lights the frame-left sides of both faces and the cup, shadows fall toward frame right.
```

A minimal edit for "make it rainy" changes only the touched spans and preserves every reference, the blocking, the camera and the light direction: add "rain streaks on the window glass and wet reflections on the sill" without rewriting the whole prompt or dropping `@{...}`.

## Editing contract

The editing intent is in the turn block of the context pack.

- **Refine (default)**: make the smallest edit that satisfies the user's request. Preserve unchanged wording, line breaks, punctuation, language and every reference. Change only the spans the request touches.
- **Write fully**: when the intent is `write_fully`, or when the current prompt has no prose outside references (for example only `@{lan#desc}`), write a complete prompt that describes subject action, environment, lighting, camera, composition and style around the existing references. Keep the existing references and add no reference the user did not mention or that is not in context.
- **Add detail**: extend existing clauses with concrete detail without changing the subject, scene or reference structure.
- **More cinematic**: strengthen lighting, lens, depth of field, framing, atmosphere and color language while preserving the subject, action and references.
- **Shorter**: compress wording to its essentials without dropping references, subject identity, main action, setting or required style guidance.
- **Change scene**: replace the environment while keeping the subject, references and any locked creative parameters; adjust lighting and spatial details to fit the new scene.
- **Templates**: when the context includes template bodies, adapt their structure and phrasing to this node, model, aspect ratio and language. Fill `{placeholder}` slots and `{a／b}` inline choices with concrete values and real references from context; never leave placeholders or paste template boilerplate unfilled.
- **Style guidance**: keep project style entities and style references in place; reflect their guidance through reference expansion and compatible wording.
- **Validation**: in prompt-help, if `propose_prompt` returns diagnostics, fix every listed diagnostic and call `propose_prompt` again in the same turn with the complete repaired prompt. Do not return only prose or a partial diff.

## Pitfalls checklist

- Inlining an entity or variant description as plain text instead of keeping `@{...}`.
- Putting a document or section reference in an image, video, or audio prompt instead of writing the needed content into the prompt.
- Deleting or dropping existing references, or adding references with invented IDs.
- Dropping a reference when changing selectors, binding `default` instead of the referenced variant state, adding `#desc` when the primary image slot must stay bound, or duplicating a prompt reference in `<inputs>`.
- Hand-writing model-native markers or placeholders (`Image 1`, `<image1>`, `<Picture 1>`, `{{ref 1}}`, `<<<image_N>>>`).
- Using metaphors, similes, idioms, chengyu or literary epithets, naming an object that should not appear, or keeping abstract quality words instead of concrete visible light, lens, material or framing choices.
- Using parameters, negative prompts or input roles the node's model schema does not support.
- Mixing languages or ignoring the node `language` parameter or project content language.
- Ignoring input slot images, their roles or mutual-exclusion rules.
- Pasting template boilerplate with unresolved placeholders.
- Rewriting the whole prompt when the request is a small refine, or keeping stale wording when the intent is `write_fully`.
- Combining a person with a location or prop reference without shot size, frame share and a same-depth size comparison, or reporting measurements read from an uncalibrated still as exact facts.
- Binding a character with a bare reference (full description expanded) in a multi-reference frame, so the description competes with the image and the face drifts.
- Using `@{character#name}` or writing a character name in plain prose outside quoted dialogue in an image/video prompt; use `@{id#image}` plus a fixed visual anchor phrase and pronouns or visual roles instead, keeping names only inside quoted spoken lines.
- Several people without position-bound references, so faces swap between characters.
- Letting a location reference's viewpoint set the camera instead of stating camera position against its landmarks.
- Claiming to have inspected an image without viewing the actual selected picture, re-reading an already visible unambiguous image, or treating viewing as binding/generation/adoption; requesting a missing picture before reusing a visible correctly mapped one.
- Copying sheet labels, grids, neutral backdrop or studio light into the described scene.
- Using a first-frame model's inability to bind references to claim a later entrance is impossible; auto-generating, auto-adopting, or mutating files or nodes in prompt-help/prompt-only work.
- Ending a prompt-help turn without a valid `propose_prompt` call, or stopping after diagnostics without repairing and calling it again.
