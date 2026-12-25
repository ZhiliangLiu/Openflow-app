---
name: image-prompting
description: 'Write and minimally edit image generation prompts with Openflow @{...} references, selector/role binding, literal visual phrasing, and multi-reference first-frame composition. Use in prompt-help or when asked to "write an image prompt", "compose a first frame", "combine these references", or "refine this image prompt".'
metadata:
  version: "1.2.0"
  displayName: Image prompt writing
  author: Openflow
---

# Image Prompt Writing

## Role and scope

Write or minimally edit the prompt of one generation node. The node kind, provider, model, prompt style, parameters, input slots, references and current prompt are in the prompt-help context pack. Image nodes are the primary target; video, audio and text nodes follow the same editing contract with their own model schema.

- In prompt-help, call `propose_prompt` once per turn with the complete proposed prompt and a one-sentence summary; it validates and returns a proposal. In ordinary chat prompt-only requests, return text without calling `propose_prompt` (available only in prompt-help) or mutating anything; other node edits keep their own flow, and questions are answered conversationally.
- In prompt-help and prompt-only work, use read-only context and visual lookup; never write files, call mutation tools, generate or auto-adopt. Only the user's Accept writes the prompt; only the user adopts a result; the model proposes.
- Write in the project content language, the node's `language` parameter when set, or the language a video format file sets; keep `@{...}` addresses and reference text in the prompt's language.
- Inspect attached or named references: reuse a visible unambiguous image (`image_id` in prompt-help); else call read-only `view_reference` with unbraced semantic addresses for the selected variant, media or frame, including missing `image_id` or `lookup="view_reference"`.
- Viewing never binds slots, generates or authorizes retries; a filename or description never proves what an image shows. Never claim inspection from names/metadata/unviewed candidates; re-inspect only if changed/ambiguous; check selectors/variants before requesting a missing picture.

## Openflow references

`protocol/mentions` owns address, selector and scope grammar; `protocol/gen-node` owns `<inputs>` roles and node XML. Keep the neutral `@{...}` DSL in source; the compiler renders native markers, so never hand-write native tokens or paste resolved descriptions.

References resolve in canvas scope; only text nodes may reference documents/sections; never reference another canvas's node or put documents/sections in media prompts. To reuse a result elsewhere, save it into an entity variant and reference the entity.

| Need | Use |
|---|---|
| Image + text | `@{entity}` / `@{entity/variant}`; Character and Location = marker + description, no name; Prop drops its name when it contains a character name or alias; other entities keep name + description |
| Style | `@{style}` expands the short `default` cue and binds the style image as `style-reference`, or as the lowest-priority `reference-image` with a role note when the model has no style slot; `@{style#image}` binds the image the same way without text |
| Text or image only | `@{entity#desc}` / `@{entity/variant#desc}`; `@{entity#image}` / `@{entity/variant#image}` |
| Text, frame or media | `#name`/`#summary` (Character `#name`: text/quoted dialogue only, warns outside quotes); `#output`, `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=80%`, `@{media:imports/...}`; `@{text-node}`/`@{doc}` in text nodes only |
| Structured slot | `<ref role="..." target="..." />` in `<inputs>`, unbraced, schema-declared, no inline duplicate |
| Role by image type | composed verified still may be `first-frame`; portraits/canonical looks, sheets = `reference-image`; tail frame = ordinary `reference-image` by default, `long-video-chaining` decides handover |
| Exclusive roles | active model schema and Inspector capability strip; never assume mixed roles are allowed |

- Keep context-pack descriptions for understanding (compiler expands refs), keep existing refs unless asked to remove one, prefer variant over `default`, never invent IDs, use only supplied addresses.
- Bare refs bind media; `#desc` drops the slot, `#image` keeps it without text. When writing fully or for faces/likeness/identity, use `#image` as the only face source; in a small Refine keep each ref's form and never drop it on selector change.
- Never repeat an inline ref in `<inputs>`; structured inputs cover non-inline roles (first frame, control map, audio) with an unbraced `target`. Prefer style refs to pasted style text. Slot order: structured inputs first, then inline refs in first-appearance order.
- Keep character names only inside quoted dialogue: media models read bare names and literal-meaning nicknames (`小X`) outside quotes as drawable text or visual cues.
- First appearance: `@{id#image}` (or bare `@{id}`) plus one fixed visual anchor phrase for hair, outfit and build, reused verbatim across shots, then the same visual role (`红衣女子`), never the name; repeat the role wherever a pronoun could mean two people. `#name` on Character is for text prompts and quoted dialogue only and warns outside quotes.

## Model-specific phrasing

- Inspect node provider, model, family, prompt style, slot syntax, supported parameters and input roles; match phrasing style (descriptive paragraphs for natural-language image models, compact phrase groups when schema calls for them, accepted vocabulary for subject, action, environment, lighting, camera, medium).
- Leave marker rendering (`Image N`, `<imageN>`, `{{ref N}}` and similar) to the compiler; never write markers or placeholders. Respect schema parameters and capacity; add no unsupported features, parameters or negative-prompt syntax.
- Negative-prompt field only when declared; otherwise write positive states instead of "no ..."/"without ..." clauses. If schema unavailable, keep the prompt neutral, model-agnostic and consistent with the phrasing already in the prompt.

## Composition, scale and literal language

- Write concrete observable details; design craft belongs to `asset-design` and `shot-craft` (camera, lens, framing, lighting, color, composition, blocking, performance, motion). Keep anatomical sides, frame sides and world landmarks distinct; prefer positive concrete wording; avoid contradictory lighting, geometry or scale.
- Combining a person with a location or prop reference: state shot size, the person's share of frame height, and a same-depth comparison against a fixed-size object using a known or proposed size in cm when available plus a body landmark (or relative landmark comparison when unknown), because references never carry size.
- Never report measurements, weights, kelvin values or ratios read from an uncalibrated still as observed facts; label proposed targets. Read actual references first; use `shot-craft` for scale rules.
- Add scale detail when writing fully, adding detail or when composition/scale is requested; a small Refine must not rewrite unrelated text. Ignore sheet annotations, grids, labels and studio backdrops.

### Literal visual language

Describe only what the camera can see — shape, proportion, color, material, texture, light, pose and motion. Never use metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object belongs in frame; replace evaluative words (`电影级`, `高级感`, `唯美`, `cinematic`, `beautiful`) with concrete light, lens, material or framing choices, because no picture proves them. A medium phrase that names an identifiable look (`写实电影画风`, `2D cel animation`, `35mm film`) is allowed inside the style short cue, paired with one or two visible traits. Quoted dialogue is exempt.

Text encoders read figurative words literally and leak associations, so rewrite to visible geometry, color and texture first:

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

Applies when a prompt combines two or more references (characters, location, props) or feeds a video node's `first-frame` role.

- **One source per face:** the image is the only source of a face; a bare character reference also expands its full description and averages the face away. If the reference shows the face, write `@{character#image}` (or `@{character/variant#image}`) plus two to four anchors this frame needs (distinguishing or state not shown, e.g. wardrobe change, wet hair, wound).
- Use one reference per person, only people/props visible here, and the variant matching framing/state; respect capacity. In a small Refine keep each reference's form; never drop it when changing a selector.
- **Roles and positions:** give each reference one role sentence stating what it supplies and does not; priority identity > space and action > optics and light > style. Bind each person to one screen position, pose and distinguishing anchor in one sentence; mention references in slot order, because faces swap when positions are implicit.
- **Space and scale:** the location reference supplies space, not camera. State camera position, height and direction against landmarks; with a spatial map restate each person's position, facing, gaze, depth, landmarks and left/right placement keeping the 180-degree line; light follows windows and practicals.
- State the people count because extra figures otherwise appear; for a crowd over 15 people, treat it as one asset, place a few foreground extras and write bodies at frame edges rather than a headcount.
- **Opening still:** compose every opener (person and prop) in opening pose/state; a previous tail frame is not such a still and is an ordinary reference by default (see `long-video-chaining`). Describe the opening pose, not the following action; keep faces visible, unobstructed and not tiny (identity comes from faces in frame 0); leave room to move.
- State hand contacts/support, one light direction, and no unexplained extra people, duplicated props or cropped hands. For bodies in contact state who is in front or behind, which way each torso faces, which surfaces touch and where the hands end, because a bare `hug` renders face to face.
- **Role limits are schema-declared:** check the active model schema and Inspector capability strip. If a first-frame mode rejects reference roles, the node cannot bind refs for anyone missing from the still — not a claim a later entrance is impossible.
- Keep every opener whose likeness/state must stay consistent in frame; describe a scripted later entrance in the prompt or its own segment with a reference.
- **Inspect and reconcile:** inspect the actual opening still with `view_reference` for identity, pose, scale, light, cleanliness and framing; reconcile written start pose to visible; repair a failed dimension per `visual-review` and `workflow` reference `references/methods/shotDesign.md` (section "First frames").
- Reuse visible correctly mapped images before requesting replacements; keep viewing read-only. For a new face from frame 0, compose a new still from canonical `#image` portraits per `long-video-chaining` Topology B, inspect it, then bind `first-frame` only after it passes and role groups allow.

## Example

Source prompt for fictional `episode01` (semantic references only):

```text
Medium two-shot at the cafe table, camera fixed at eye level. Frame left: @{alice/winter#image} faces right, right hand gripping the cup handle; frame right: @{bob#image} faces left, left palm flat under the cup base. Both look down at the single cup held between them; @{media:imports/cafe-ref.png} supplies only room layout and counter, not camera. Overcast window light from frame left; shadows fall toward frame right.
```

A minimal edit for "make it rainy" adds "rain streaks on the window glass and wet reflections on the sill" without rewriting the prompt or dropping `@{...}`.

## Editing contract

The editing intent is in the turn block of the context pack.

| Intent | Change |
|---|---|
| Refine (default) | Smallest edit; preserve unchanged wording, line breaks, punctuation, language and references; change only touched spans. |
| Write fully | `write_fully` or no prose outside references (e.g. only `@{lan#desc}`): write complete prose covering subject, action, environment, lighting, camera, composition and style around existing refs; add no unmentioned or out-of-context ref. |
| Add detail | Add concrete detail to clauses without changing subject, scene or reference structure. |
| More cinematic | Strengthen lighting, lens, depth of field, framing, atmosphere and color language, preserving subject, action and refs. |
| Shorter | Compress to essentials without dropping refs, identity, main action, setting or required style guidance. |
| Change scene | Replace environment, keeping subject, refs and locked creative parameters; adjust lighting and spatial details. |

- **Templates and style:** adapt template structure and phrasing to this node/model/aspect ratio/language; fill `{placeholder}` and `{a／b}` with concrete values and real references; never leave placeholders; keep project style entities/references and reflect their guidance through expansion and compatible wording.
- **Validation:** in prompt-help, fix every diagnostic `propose_prompt` returns and call it again in the same turn with the complete repaired prompt; never return only prose or a partial diff.

## Pitfalls checklist

- References: `@{...}` only in source; existing refs kept; no invented IDs, docs in media prompts, inline/`<inputs>` duplicates, native markers or placeholders.
- Literal language: visible shape, proportion, color, material, texture, light, pose and motion only; no metaphors, idioms, literary epithets or evaluative words; medium phrases only in the style cue; nouns belong in frame; quoted dialogue exempt.
- Naming: character names and literal-meaning nicknames (`小X`) stay in quoted dialogue; first appearance pairs the reference with one fixed anchor phrase reused verbatim, then the same visual role; no `@{character#name}` outside dialogue.
- Multi-reference: one `@{character#image}` per face plus two to four anchors; role sentence and owner per ref; positions, count, facing, gaze, depth, landmarks, 180-degree line, scale trio, one light direction; location gives space not camera; schema exclusive roles and capacity checked.
- Still: every opener in opening pose/state, faces visible/unobstructed/not tiny, room to move; inspect chosen images and actual still with `view_reference`, exclude sheet artifacts, reconcile start pose; viewing read-only and separate from binding/generation/adoption.
- Contract: requested intent only; schema parameters, language, negative fields and placeholders respected; prompt-help ends with valid `propose_prompt` call and repaired diagnostics; ordinary chat never calls it, writes, generates or auto-adopts.
- Checks: uncalibrated measurements, weights, kelvin values and ratios are targets not facts; only declared params/roles/negative fields; recheck exclusive roles, capacity and schema in active model schema and Inspector strip.
