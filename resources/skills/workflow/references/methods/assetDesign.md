# Asset design

The ceiling on video consistency is set by assets, not by prompts. This document covers: **what is worth making into an asset, how to derive a design from the plot, how to design the sheet, how to divide responsibility among references, how to test, and how to revise**. Assets cover only inherent color and surface—the inherent colors and textures of clothes, hair, walls, and props; the lighting and grading within a shot do not belong to assets.

Craft and storage owners: `asset-design` covers Library entities, variants, templates, and reference-sheet nodes; `character-design`, `environment-design`, `prop-design`, `visual-style` cover design craft; `reference-analysis` and `reference-binding` cover inspecting pictures, assigning roles, and binding; `lighting-and-color` covers shot light and color. Load them directly when that craft is in scope; pointers are conditional.

When you do not need this document: existing assets are sufficient so you reuse them directly; a single shot with no references and no need for cross-shot consistency; pure text-to-video. This method does not require biographies or concept books, nor viewpoints you will not use.

## 1. Identification: what should become an asset

**Make it only when all three are met**: it actually appears in frame, takes part in a visible action, and needs to be reused or referenced separately. Do not create a separate asset for people or things only mentioned in dialogue; incidental decoration and background passers-by; pure voice characters (keep the voice identity, no portrait); momentary expressions, turns, or local close-ups.

- **A key prop is defined by its use, not by an action.** A cup being picked up does not automatically become an asset; make it one only when the plot uses it to convey information, trigger an event, or complete a key interaction, and it will be reused later.
- **When to create a variant**: outfit changes, persistent injuries, obvious soiling, body changes, loss of a fixed item—only those affecting later recognition. Record them along the plot as "original state → trigger event → new state → duration". Momentary emotions get no variant.
- **When to create a separate location**: repeated use, closer framing, or movement across areas need only one spatial master plus sub-areas; damage, furnishing movement, or weather changes that actually occur get a separate state. Do not force-merge just because they share a building, and do not redo just because the camera position changed.
- **Groups**: classify a single unnamed person, a small group of known size, or a larger group; record the plot headcount and the design sample count separately.
- **Single-episode characters**: people who appear in only one episode but have a face and a role do not become Library entities. If they appear in two or more segments, make one single-episode reference image (named with the episode number, e.g. "Client - Episode 1") so those segments use the same face; if only one segment, no image—describe appearance in words in the prompt. Count segments after segmentation: the asset table is written before segmentation, so mark single-episode characters "to be determined after segmentation", then update the table after segmentation leaving no "to be determined". Characters also appearing in later episodes are recurring.
- **Numbers in frame**: numbers on screen (phone numbers, license plates, house numbers, building numbers, order numbers) use the same notation throughout script, asset table, and prompts; spelled-out words and Arabic numerals count as two notations ("four-zero-three" and "403"), so pick one.
- **Voice characters**: characters appearing only as off-screen voice or narration keep the voice identity, source of their lines, and a voice description (age/accent, pitch/timbre, speech rate/way of speaking, how emotions change). Dialogue does not imply an external voice sample must exist: when the model supports native voice, the confirmed text description is enough.

## 2. Inventory and asset table

During inventory, merge aliases of the same identity; record the source (scene, event, segment) and applicable scope; mark which already exist in the original text and which are proposals; mark which old images are usable. Reuse a genuinely readable, sufficient old image directly rather than redoing it to unify the layout. Do not claim the whole film is complete just because the first segment is ready.

The asset table can merge into an existing production document; leave at least this per item:

| Field | Content |
|---|---|
| Identifier and name | Stable ID, name |
| Type and state | Character / scene / prop; master or variant |
| Source and scope | Scene, event, segment, or designated design use |
| Anchors and keep items | Appearance or structure anchors; what must be kept, what is allowed to change |
| Existing file | Actual location; write "missing" if missing |
| Handling in this pass | Reuse / add image / make variant |
| Status | To design / to generate / to accept / adopted |

Compress each design into one sentence: **object identity, identification anchors, structural relationships, current state, allowed changes**. Keep the derivation in the asset entry and do not stuff whole paragraphs into the generation prompt.

## 3. Design: derive from plot facts

The entry point is not "fill in appearance fields for everyone", it is **what the audience needs to recognize and what the character actually has to do**. Sort material into **fact** (age, appearance, clothing, objects, injuries, space, events already written—inherit directly, keep source), **constraint** (era, region, medium, identity relationships, way of acting, ability boundaries—rule out incompatible options, do not expand into backstory), and **proposal** (silhouette, structure, color scheme, material added for recognition or production—mark as proposal with reason; do not add abilities, secrets, or plot clues). Leave one basis for each design ("short hem: for the climbing already written, proposal").

### Characters

State each recurring character's function in the current scene in one sentence ("responsible for leading the way, but unwilling to hand over the key"); do not decide looks by good or bad. Craft design belongs to `character-design`. Workflow checks: main serial characters must be recognizable within about three seconds of first appearance via silhouette, class markers, occupational traces, or one signature accessory, not caption bars. When a character has a public identity versus a hidden trump card, the normal-state sheet draws only the public look with at most one subtle hint; the revealed look is a separate variant. In motion comics, recurring characters' main colors must not clash, and glow, aura, and trigger effects stay in shots or variant states, not the normal-state sheet. When two people look alike, do "who is who": separate them by visible differences such as mass, clothing, and standing position, and declare in assets and prompts that they are not confused or swapped.

### Scenes

First the **spatial master**, then framing; sub-areas take only part of the master. Craft belongs to `environment-design`. Workflow checks: write relationships with anchors ("the entrance faces the counter, a long table under the side window, enough room between table and counter for two people to pass") and use left/right without a reference point sparingly; changing framing must not turn the original long table into a more photogenic round table; **one image allows only one location**, and a location too wide declares "only this part appears in this segment". Objects outside frame continue to exist.

### Props

Craft belongs to `prop-design`. Workflow checks: first check whether the prop already appeared in a character's look or scene furnishings and inherit the same design; write passwords, inscriptions, and seals only when the plot has given them—the content of an unknown letter must not be filled in as an answer by the art. Object prominence follows reveal timing; do not expose evidence that should stay hidden ahead of time.

### Groups

Fix common items first (identity, clothing era, material and craft, color range, relationship to the subject), then pick samples covering the real differences (age, mass, duty clothing). Small-group members needing consistent recognition get stable identifiers and individual assets; a large group defines only the allowed appearance range, and three samples never become the full plot headcount.

## 4. How to design the sheet

The three sheet types each handle one thing; mixing them pollutes each other: **the character sheet delivers only identity, the location sheet only space, the prop sheet only the object.** Asset images are references for long-term cross-shot use, not the first frame of a particular shot; one asset set has one fixed version referenced by every shot.

Use the templates, layouts, and slot rules in [asset image prompt structure](formatRules/assets.md) and the entity/sheet workflow in `asset-design`; do not restate or fork them here. The sheet delivers identity, structure, inherent material color, and surface; the light type, color cast, and depth of field on the sheet must not be inherited by shots—shot light belongs to `lighting-and-color`, enduring art direction to `visual-style`. An asset image is "one surgical operation": one prompt solves one goal; only the video prompt writes space, light, and performance. Choose the aspect ratio by "what must be fully shown" (full body for character sheet, volume for location, clear structure for prop); model selection follows the project `AGENTS.md`, and when in-frame text, multi-reference editing, or a wide aspect ratio is needed, first check whether the current model supports it.

## 5. Reference responsibilities and priority

Priority is fixed: **identity > space and action > optics and light > style**. A location reference does not override the shot's camera position; a style reference does not override identity, blocking, and light.

**A reference image is the truth of identity; text only supplements the anchors this shot needs.** A long appearance description competes with the reference image and averages the face away. Keep only one source for a face. Inspect actual reference pictures with `view_reference` before assigning responsibilities or diagnosing conflicts; reuse a visible correctly mapped image before requesting a missing one, and remember viewing is read-only and separate from binding generation slots. Attribute ownership and conflict fixes are in `reference-analysis`; selector and role choices in `reference-binding`; reference grammar and node input roles in `protocol/mentions` and `protocol/gen-node`.

## 6. Ten tests, adoption and acceptance

A pretty sheet proves nothing; an asset only counts if it survives in motion. **Ten tests**: different actions, different shot sizes, different locations, generated ten times, and all ten are recognizable as the same person. Test the character together with their location. Add four pressures—**crying, laughing, speaking, making a phone call**—because a calm close-up is the most alike and the most deceptive. Testing is generation, and every batch must ask the user first; test a small batch first and fill up after passing. If it breaks, revise the wording first; **rebuild the asset only when the same problem appears a second time**.

Acceptance: identity and structure correct; body complete (not cropped at head, body, or feet); panel/view order and state consistent; spatial layout traversable; no smuggled subject (no room in character sheet, no person in location sheet); plot cross-check (character can do scripted actions, scene is traversable, props usable). Keep test records—action, shot size, location, pass count—with one conclusion: **pass / revise wording / rebuild**.

**Connecting asset generation nodes to entities**: entities live in the Global Library (`entities/**/*.xml`) visible from every canvas. Follow `protocol/gen-node` and `protocol/mentions`. Author each reference-sheet `<image-gen>` node with `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}`) in `<prompt>` instead of pasting raw description prose. When generating a non-default variant that must stay on-model with `default`, add `<ref role="reference-image" target="<entity>/default#image" />` in `<inputs>` (structured targets are unbraced semantic addresses). Ordinary node adoption never writes `entities/**/*.xml`—adoption is the user's choice; only an explicit save-to-entity step imports an independent copy into `media/imports/` and updates the variant's `<media>` list. To reuse a result in another canvas, promote it into the variant and reference the entity; do not copy the node.

**After adoption**: store adopted and candidates separately; video references only the asset's identity, space, structure, and inherent color, not the sheet's background, light, grid, or number of views; record version and impact scope so revisions show which segments must be redone.

## 7. Revising assets and variants

**Change only the changed part.** Re-rendering the whole sheet sends identity through the model again and degrades it. **A variant is changed from the previous state, not rebuilt from the master**: the master is only an identity reference; outfit changes, wounds, and soiling change from the image of the most recent state; degradation accumulates and never rolls back—injuries, dirt, and damage from the previous scene carry over.

**Which reference image the variant is written against**: know which state the referenced image is in, then write the complete differences relative to it—injuries and damage that remain valid must be written or the model restores them by default (scene 2 left sleeve torn, scene 4 badge missing, scene 6 changing clothes: reference the base image with "the tear on the left sleeve is kept, the chest badge is missing"; writing only "remove the badge" restores the sleeve; changing clothes can undo clothing damage but cannot heal the coexisting hand wound). One image represents one state; merge and reuse when adjacent states look the same.

**How much change stops being retouching**: one place only, everything else unchanged → retouching; two or more places, or composition/identity/shot size → rebuild the whole sheet. Retouching uses the four lines in [asset image prompt structure](formatRules/assets.md) section 6. Change one theme at a time. **The face is a no-touch zone**: do not reshape, beautify, smooth skin, slim the face, change age, or relight—smoothing the face flat just by changing a coat is the most common accident.

**Give a new state a new name; do not overwrite the old file.** Name according to project `AGENTS.md` (default `character-state-version`); day, night, and rain in the same space are separate assets. State-design wording lives in `character-design`, `environment-design`, and `prop-design`; Library entity/variant storage, templates, and reference-sheet nodes live in `asset-design`.
