---
name: image-prompting
description: 'Write and minimally edit image generation prompts with Openflow @{...} references, model-specific phrasing, and composition vocabulary.'
metadata:
  version: "1.1.0"
  displayName: Image prompt writing
  author: Openflow
---

# Image Prompt Writing

## Role and scope

Write or minimally edit the prompt of one generation node. The node kind, provider, model, prompt style, parameters, input slots, references and current prompt are in the prompt-help context pack. Image nodes are the primary target; video, audio and text nodes follow the same editing contract with their own model schema.

- In a prompt-help session, call `propose_prompt` once per turn with the complete proposed prompt and a one-sentence summary. The tool validates the prompt and returns a proposal to the user; never write files or call file, shell or canvas tools.
- The user decides. Only the user's Accept writes the node prompt; the model only proposes.
- Write the prompt in the project content language, or in the node's `language` parameter when one is set. Keep `@{...}` addresses unchanged and keep reference text in the prompt's language.
- When the user asks a question outside a prompt-help session, answer in the conversation instead of proposing a file change.

## Openflow reference rules

Keep the neutral `@{...}` DSL in the source prompt. The compiler translates references into model-native markers; never hand-write native tokens or paste resolved reference descriptions as plain text. References resolve in the node's canvas scope: same-canvas nodes and Global Library entities; text generation nodes may also reference documents and sections. Never reference a node in another canvas. Image, video, and audio prompts never reference documents or document sections. To reuse a result elsewhere, save it into an entity variant and reference the entity (see `protocol/mentions`).

| Form | Prompt text | Media binding |
|---|---|---|
| `@{entity}` or `@{entity/default}` | Entity display name followed by its description | Binds the default variant's primary image or video frame in image and video generation; style entities use `style:` and prefer the style-reference slot |
| `@{entity/variant}` | Variant breadcrumb followed by the variant description | Binds the referenced variant's primary media |
| `@{entity#desc}`, `@{entity/variant#desc}` | Exact description only | Binds no image slot |
| `@{entity#name}`, `@{entity#summary}` | Exact name or summary | Binds no media |
| `@{node}` on an upstream image, video or audio generation node | Display name | Binds the adopted output as the matching slot (image, video, audio or voice) when the model accepts it |
| `@{text-node}` or `@{text-node#output}` | Expands the adopted text output | Binds no media |
| `@{node#name}` | Exact display name only | Binds no media |
| `@{node#output}` on an image, video or audio node, `@{node#image}`, `@{node#first}`, `@{node#last}`, `@{node#t=...}`, `@{node#f=...}`, `@{node#at=...}` | Replaces the reference with the neutral slot token for the explicit output or frame | Binds the explicit output or frame |
| `@{doc}` or `@{doc/section}` (text generation nodes only) | Expands the document or section body; references inside expand as names without binding slots. Never use in image, video, or audio prompts. | Binds no media |
| `@{media:imports/...}`, `@{media:outputs/...}` | Replaces the reference with the neutral slot token for the media | Binds the media path directly; image and video frame selectors apply |

Rules that follow from the table:

- Use the descriptions in the context pack to understand who and what is referenced, then write composition, action and lighting around the reference without copying the description into plain text. The compiler expands the description itself.
- Keep every existing reference unless the user explicitly asks to remove it. A bare entity reference carries the primary image slot; choosing `#desc` drops that slot while keeping the description text, so use `#desc` only when the prompt should describe the subject without binding its image.
- Do not repeat a prompt reference as a structured `<inputs>` binding. Structured inputs are for roles that are not written inline, such as a first frame, control map or audio track.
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

Write concrete, observable details and keep them consistent:

- **Shot size and framing**: extreme wide, wide, establishing, full, medium, medium close-up, close-up, extreme close-up, insert; subject placement, rule of thirds, centered symmetry, foreground/midground/background layers, negative space, headroom and look room.
- **Camera angle and height**: eye-level, low angle, high angle, overhead, bird's-eye, dutch tilt, over-the-shoulder, point of view.
- **Lens and focus**: wide-angle, standard, telephoto, macro; shallow or deep depth of field, bokeh, focus plane, perspective compression or expansion.
- **Action and pose**: concrete pose, gesture, gaze and expression; for video or sequences, time-ordered action beats from opening to closing state.
- **Lighting and color**: key, fill and rim light direction; soft or hard light; time of day; practical sources; color temperature; palette, contrast and saturation.
- **Material and medium**: surfaces, textures, weather, rendering or photographic medium, film grain, painterly or illustrative treatment when it fits the style.
- **Spatial consistency**: keep left/right placement, light direction, prop positions, costume and geography consistent across references, variants and input frames.
- **Scale**: when the prompt combines a person with a location or prop reference, state shot size, the person's share of the frame height, and a same-depth comparison against a fixed-size object in centimeters plus a body landmark, because reference images never carry size; see [shot design](../workflow/references/methods/shotDesign.md#8-scale) for the rules and real-size table. Before writing scale, look at the attached reference images, take anchors only from objects they actually show (or the script names), and state the character's shot size and frame share when its reference is a close-up; follow the "Read the references first" steps in [shotDesign.md](../workflow/references/methods/shotDesign.md#8-scale). Add this wording when writing fully, adding detail, or when the user's request is about composition or scale; a small Refine must still not rewrite unrelated text.

Prefer positive, concrete wording. Replace negations with the desired state ("clear sky" instead of "no clouds") unless the model has a negative prompt. Avoid contradictory lighting, geometry or scale, and keep continuity with the referenced variant and default variant descriptions, the first or last input frame, and the style entities.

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
- **Validation**: if `propose_prompt` returns diagnostics, fix every listed diagnostic and call `propose_prompt` again in the same turn with the complete repaired prompt. Do not return only prose or a partial diff.

## Pitfalls checklist

- Inlining an entity or variant description as plain text instead of keeping `@{...}`.
- Putting a document or section reference in an image, video, or audio prompt instead of writing the needed content into the prompt.
- Deleting or dropping existing references, or adding references with invented IDs.
- Adding `#desc` when the primary image slot must stay bound, or duplicating a prompt reference in `<inputs>`.
- Hand-writing model-native markers or placeholders (`Image 1`, `<image1>`, `<Picture 1>`, `{{ref 1}}`, `<<<image_N>>>`).
- Using parameters, negative prompts or input roles the node's model schema does not support.
- Mixing languages or ignoring the node `language` parameter or project content language.
- Ignoring input slot images, their roles or mutual-exclusion rules.
- Pasting template boilerplate with unresolved placeholders.
- Rewriting the whole prompt when the request is a small refine, or keeping stale wording when the intent is `write_fully`.
- Combining a person with a location or prop reference without shot size, frame share and a same-depth size comparison, so the model copies each reference's own framing (person huge, room tiny).
- Ending a turn without a valid `propose_prompt` call, or stopping after diagnostics without repairing and calling it again.
