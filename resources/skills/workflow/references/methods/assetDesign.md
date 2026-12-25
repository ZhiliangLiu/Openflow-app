# Asset design

The ceiling on video consistency is set by assets, not prompts. Covers **what is worth making into an asset, deriving design from plot facts, designing the sheet, dividing reference responsibilities, testing, and revising**. Assets cover only inherent color and surface; shot lighting and grading do not belong to assets.

Owners: skill `asset-design` covers Library entities, variants, templates, design craft for characters, locations, props, and styles, and reference-sheet nodes; skill `visual-review` covers inspecting actual pictures and acceptance evidence; skill `shot-craft` covers shot light, color, and first-frame composition craft; `references/methods/formatRules/assets.md` owns sheet templates, slots, and layout rules. Load owners directly when their scope applies; pointers are conditional.

When you do not need this document: existing assets suffice and can be reused directly; a single shot has no references and no cross-shot consistency need; pure text-to-video. No biographies, concept books, or viewpoints you will not use.

## 1. Identification: what should become an asset

**Make it only when all three are met**: it appears in frame, takes part in a visible action, and needs reuse or separate reference. Skip people or things only mentioned in dialogue, incidental decoration, background passers-by, pure voice characters (keep voice identity, no portrait), and momentary expressions/turns/local close-ups.

- **A key prop is defined by use, not by an action.** A cup being picked up does not automatically become an asset; make it one only when the plot uses it to convey information, trigger an event, or complete a key interaction, and it will be reused.
- **Variant**: outfit changes, persistent injuries, obvious soiling, body changes, or loss of a fixed item—only what affects later recognition. Record along the plot as "original state → trigger event → new state → duration"; momentary emotions get none.
- **Location state**: damage, furnishing movement, or weather changes that actually occur get a separate state; repeated use, closer framing, or movement across areas needs one spatial master plus sub-areas. Do not force-merge shared buildings, or redo for a camera position change.
- **Groups**: classify a single unnamed person, a small known-size group, or a larger group; record plot headcount and design sample count separately.
- **Single-episode characters**: people in only one episode with a face and role do not become Library entities. If they appear in two or more segments (`>= 2`), make one single-episode reference image (named with the episode number, e.g. "Client - Episode 1") so those segments share one face; if only one segment, no image—describe appearance in prompt words. Count segments after segmentation: the asset table is written before segmentation, so mark single-episode characters "to be determined after segmentation", then update the table after segmentation leaving none. Characters appearing in later episodes are recurring.
- **Numbers in frame**: on-screen numbers (phone, license plate, house/building/order numbers) use one notation throughout script, asset table, and prompts; spelled-out words and Arabic numerals are two notations ("four-zero-three" vs "403").
- **Voice characters**: keep voice identity, line source, and a voice description (age/accent, pitch/timbre, speech rate/manner, emotional changes). Dialogue does not require an external voice sample; when native voice is supported, confirmed text description is enough.

**Tier by appearance frequency × narrative weight**, and spend the work from the top:

| Tier | Which | Build |
|---|---|---|
| Core | Recurs and drives the plot: protagonist, opponent, main location, core prop | Full sheet, variants, motion test (section 6) |
| Recurring | Recurs with a small part, or appears rarely but turns the plot | One sheet or main image; variants only when the state changes |
| Single-episode | Extras and one-off places or props | The single-episode rule above; never saved in the Global Library, because later episodes would inherit clutter |

**Location masters rank with character sheets**: a space drifts faster than a face, since every new angle invents walls, doors, and light. **In a pilot, build only what appears in it**: episodes 1–3 for a 3-episode pilot, episode 1 for a 1-episode pilot. List later assets without images until the pilot passes.

## 2. Inventory and asset table

Merge aliases of the same identity; record source (scene, event, segment) and applicable scope; mark what exists in the original text versus proposals and which old images are usable. Reuse a genuinely readable, sufficient old image directly rather than redoing it to unify layout. Do not claim the whole film is complete because the first segment is ready.

The asset table may merge into an existing production document; keep at least:

| Field | Content |
|---|---|
| Identifier and name | Stable ID, name (locations and props: neutral, without a character name), aliases |
| Type and state | Character / location / prop; state number and its exact variant ID (section 7) |
| Source and scope | Scene, event, segment, or designated design use |
| Anchors and keep items | Appearance or structure anchors; what must be kept or may change |
| Existing file | Actual location; write "missing" if missing |
| Handling in this pass | Reuse / add image / make variant |
| Status | To design / to generate / to accept / adopted |

Compress each design into one sentence: **object identity, identification anchors, structural relationships, current state, allowed changes**. Keep derivation in the asset entry, not whole paragraphs in a generation prompt.

## 3. Design: derive from plot facts

Start from **what the audience needs to recognize and what the character actually has to do**. Sort material into **fact** (written appearance, clothing, objects, injuries, space, events—inherit directly, keep source), **constraint** (era, region, medium, identity relationships, behavior boundaries—rule out incompatible options, do not expand into backstory), and **proposal** (silhouette, structure, color scheme, material added for recognition or production—mark proposal with reason; no added abilities, secrets, or plot clues). Leave one basis for each design ("short hem: for the climbing already written, proposal"). Design craft belongs to skill `asset-design`.

Workflow checks: recurring characters must be recognizable within about three seconds via silhouette, class markers, occupational traces, or one signature accessory, not caption bars; a hidden identity draws only the public look with at most one subtle hint on the normal sheet, with the revealed look as a separate variant. Location: neutral spatial `name`, the owner's version ("Lin Xiao's bedroom") in `<alias>`, and a `<desc>` of physical facts only—no character names, actions, or time-of-day cast, but with fixed light source positions; spatial master first, then framing; write anchor relationships ("entrance faces counter, long table under side window"), use left/right sparingly, and keep one location per image. Prop: open `<desc>` with the object category and keep character names out of `name` and `<desc>`; inherit any existing design from a character's look or scene furnishings; write passwords, inscriptions, and seals only when the plot gives them, and let prominence follow reveal timing. Two look-alike people need visible differences (mass, clothing, position) and a declared "who is who". Large group → crowd asset plus foreground extras.

## 4. How to design the sheet

The three sheet types each handle one thing; mixing pollutes them: **character sheet delivers only identity, location sheet only space, prop sheet only the object.** Asset images are references for long-term cross-shot use, not the first frame of a shot; one asset set has one fixed version referenced by every shot.

Use templates, layouts, and slot rules in `references/methods/formatRules/assets.md` and the entity/sheet workflow in skill `asset-design`; do not fork them here. The sheet delivers identity, structure, inherent material color, and surface; its light type, color cast, and depth of field must not be inherited by shots—shot light and color belong to skill `shot-craft`, enduring art direction to the Library style entity, whose `default` variant is the short cue with the style image and whose `bible` variant holds the axis lines (`references/globalStyle.md`). An asset image is "one surgical operation": one prompt solves one goal; only the video prompt writes space, light, and performance. Choose aspect ratio by what must be fully shown; model selection follows `openflow.toml` defaults and the configured model (see `references/preferences.md`); check the active schema supports in-frame text, multi-reference editing, or a wide ratio when needed.

## 5. Reference responsibilities and priority

Priority is fixed: **identity > space and action > optics and light > style**. A location reference does not override camera position; a style reference does not override identity, blocking, and light.

**A reference image is the truth of identity; text only supplements the anchors this shot needs.** A long appearance description competes with the reference image and averages the face away; keep one source for a face. Inspect actual reference images before assigning responsibilities or diagnosing conflicts; use skill `visual-review` for viewing and evidence rules, reuse a visible correctly mapped image before requesting a missing one, and remember viewing is read-only and separate from binding slots. Ownership and conflict fixes follow skills `asset-design` and `visual-review`; selector/role choices follow skills `image-prompting`, `video-prompting`, and `protocol/mentions`; node input roles follow skill `protocol/gen-node`.

## 6. Adoption and acceptance

A pretty sheet proves nothing; an asset only counts if it survives in motion. Start with a single test matching the storyboard: one action, shot size, and location, testing the character together with the location. Expand testing—different actions, shot sizes, locations, repeated generations until recognizable as the same person—only when the asset is central or a failure suggests more coverage. Add pressures (crying, laughing, speaking, phone call) only when those states are planned; a calm close-up is the most alike and most deceptive. **Before expanding the full batch, test the four core assets in motion**: protagonist, opponent, main location master, core prop, in as few short clips as cover them. A flaw found here costs four images, not the whole batch. Testing is generation; every batch asks the user first; test a small batch first and fill up after passing. If it breaks, revise wording first; rebuild the asset only when the same problem appears a second time.

Acceptance: identity and structure correct; body complete (not cropped); panel/view order and state consistent; spatial layout traversable; character sheet contains only the character and location sheet only the place; plot cross-check (character can do scripted actions, scene traversable, props usable). Keep test records—action, shot size, location, pass count—with one conclusion: **pass / revise wording / rebuild**.

**Connecting asset generation nodes to entities**: entities live in the Global Library (`entities/**/*.xml`) visible from every canvas; reference-sheet node wiring and entity references follow skills `protocol/gen-node`, `protocol/mentions`, `asset-design`, and `protocol/entity`, with sheet prompt forms in `references/methods/formatRules/assets.md`. Run `check_creative_document` on the entity XML (`entities/*.xml`) and the node files before handoff. Ordinary node adoption never writes `entities/**/*.xml`—adoption is the user's choice; only an explicit save-to-entity step imports an independent copy into the variant. To reuse a result in another canvas, promote it into the variant and reference the entity; do not copy the node.

**After adoption**: store adopted and candidates separately; video references only the asset's identity, space, structure, and inherent color, not sheet background, light, grid, or view count; record version and impact scope so revisions show which segments must be redone.

## 7. Revising assets and variants

**Change only the changed part.** Re-rendering the whole sheet sends identity through the model again and degrades it. **A variant is changed from the previous state, not rebuilt from the master**: the master is only an identity reference; outfit changes, wounds, and soiling change from the most recent state's image; degradation accumulates and never rolls back—injuries, dirt, and damage carry over.

**Which reference image the variant is written against**: know the referenced image's state, then write complete differences relative to it—still-valid injuries and damage must be written or the model restores them by default (scene 2 left sleeve torn, scene 4 badge missing, scene 6 changing clothes: reference base with "the tear on the left sleeve is kept, the chest badge is missing"; writing only "remove the badge" restores the sleeve). One image represents one state; merge and reuse when adjacent states look the same.

**How much change stops being retouching**: one place only, everything else unchanged → retouching; two or more places, or composition/identity/shot size → rebuild the whole sheet. Retouching uses the four lines in `references/methods/formatRules/assets.md` section 6. Change one theme at a time. **The face is a no-touch zone**: preserve face shape, skin texture, age, and lighting exactly so a coat change does not flatten or beautify the face.

**Give a new state a new variant.** Add `<variant id="...">` with its own `<desc>` and media inside the owning entity XML under `entities/**/*.xml`, and keep old variants and files intact. Number states in story order and put the same number in the asset table and the variant ID, so a storyboard row binds one exact look: state 01 is `default`, the next is `state02-torn-sleeve`, referenced as `@{linxiao/state02-torn-sleeve}`. Use the project `AGENTS.md` naming convention instead when set; day, night, and rain in the same space are separate variants or media states. Entity storage and schema follow skills `protocol/entity` and `asset-design`.
