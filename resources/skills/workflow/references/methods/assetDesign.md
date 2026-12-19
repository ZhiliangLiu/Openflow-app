# Asset design

The ceiling on video consistency is set by assets, not by prompts. This document covers: **what is worth making into an asset, how to derive a design from the plot, how to design the sheet, how to divide responsibility among references, how to test, and how to revise**.

Assets cover only inherent color and surface: the inherent colors and textures of clothes, hair, walls and props; the lighting and grading within a shot do not belong to assets.

This reference remains the workflow-owned SOP asset-design method, with its numbered sections stable. Focused design craft lives in the standalone skills: `character-design`, `environment-design`, `prop-design` and `visual-style` cover character, location, prop and art-direction design; `reference-analysis` and `reference-binding` cover inspecting actual reference pictures, assigning roles and choosing selectors; `lighting-and-color` covers shot light and color; `asset-design` covers Library entity/variant storage, templates and reference-sheet nodes. Use `read_skill` with those names when needed.

When you do not need to read this document: existing assets are sufficient so you reuse them directly; a single shot with no references and no need for cross-shot consistency; pure text-to-video. This method does not require filling in character biographies or concept books, nor drawing viewpoints you will not use.

## 1. Identification: what should become an asset

**Make it only when all three are met**: it actually appears in frame, takes part in a visible action, and needs to be reused or referenced separately.

Do not create a separate asset for: people or things only mentioned in dialogue; incidental decoration and background passers-by; pure voice characters (keep only the voice identity, no portrait); momentary expressions, turns, local close-ups.

- **A key prop is defined by its use, not by an action.** A cup being picked up does not automatically become an asset; make it an asset only when the plot uses it to convey information, trigger an event or complete a key interaction, and it will be reused later.
- **When to create a variant**: outfit changes, persistent injuries, obvious soiling, body changes, loss of a fixed item — only those that affect later recognition. Record them along the plot as "original state → trigger event → new state → duration". Momentary emotions do not get a variant.
- **When to create a separate location**: the same location used multiple times, framing getting closer, characters moving across areas — all need only one spatial master plus sub-areas; when damage, furnishing movement or weather changes actually occur, record a separate state. Do not force-merge just because they are in the same building, and do not redo just because the camera position changed.
- **Classify groups first**: a single unnamed person, a small group of known size, or a larger group. Record the plot headcount and the design sample count separately.
- **Single-episode characters**: people who appear in only one episode but have a face and a role do not become Library entities. If they appear in two or more segments, make one single-episode reference image (named with the episode number, e.g. "Client - Episode 1") to ensure these segments use the same face; if they appear in only one segment, do not make an image, and describe the appearance in words in the prompt. The number of segments they appear in is counted after the segments are determined: the asset table is written before segmentation, so mark single-episode characters as "to be determined after segmentation", then after segmentation update the asset table according to the actual segment count, leaving no "to be determined". Those who will also appear in later episodes are not single-episode characters and are treated as recurring characters.
- **Numbers in frame**: numbers that appear on screen such as phone numbers, license plates, house numbers, building numbers and order numbers must use the same notation throughout the script, asset table and prompts; spelled-out words and Arabic numerals also count as two notations ("four-zero-three" and "403"), so pick one.
- **Voice characters**: characters that appear only as off-screen voice or narration keep the voice identity, the source of their lines and a voice description (age and accent, pitch and timbre, speech rate and way of speaking, how emotions change). Having dialogue does not mean an external voice sample must exist: when the model supports native voice, the confirmed text voice description is enough.

## 2. Inventory and asset table

During inventory, do four things along the way: merge aliases of the same identity; record the source (scene, event, segment) and applicable scope; mark which already exist in the original text and which are proposals; mark which already have old images usable. If an old image is genuinely readable and sufficient, reuse it directly; do not redo it just to unify the layout. Do not claim the whole film is complete just because the first segment is ready.

The asset table can be merged into an existing production document; leave at least this for each item:

| Field | Content |
|---|---|
| Identifier and name | Stable ID, name |
| Type and state | Character / scene / prop; master or variant |
| Source and scope | Scene, event, segment, or designated design use |
| Anchors and keep items | Appearance or structure anchors; what must be kept, what is allowed to change |
| Existing file | Actual location; write "missing" if missing |
| Handling in this pass | Reuse / add image / make variant |
| Status | To design / to generate / to accept / adopted |

Compress each design into one sentence: **object identity, identification anchors, structural relationships, current state, allowed changes**. Keep the derivation in the asset entry, and do not stuff whole paragraphs into the generation prompt.

## 3. Design: derive from plot facts

The entry point is not "fill in appearance fields for everyone", it is **what the audience needs to recognize and what the character actually has to do**. Work through three layers:

| Layer | Find in the material | How to use |
|---|---|---|
| Fact | Age, appearance, clothing, objects, injuries, space, events already written | Inherit directly, keep the source |
| Constraint | Era, region, medium, identity relationships, way of acting, ability boundaries | Rule out incompatible options, do not expand into a new backstory |
| Proposal | Silhouette, structure, color scheme, material that must be added for recognition, action or production | Mark it as a proposal with the reason; do not add abilities, secrets or plot clues |

Leave one basis for each design ("short hem: for the climbing already written, proposal").

### Characters

First state in one sentence their function in the current scene ("responsible for leading the way, but unwilling to hand over the key"); do not decide their looks by good or bad. Then derive in order, where each later step must explain the earlier one:

1. **Action requirements**: do they need to run, climb, hide, sit for a long time or perform fine operations; can the hem, cuffs, shoes and carry positions support it
2. **Recognition at a distance**: proportions, silhouette, hairstyle or head features, recognizable at commonly used shot sizes
3. **Recognition up close**: a small number of stable facial, skin or hair features; do not build identity by piling on jewelry and scars
4. **Identity and environment**: clothing layers, craft, wear marks consistent with the era, lifestyle and local environment
5. **Same-scene relationships**: put people who are often in frame together side by side and check whether their silhouettes, mass, brightness and color blocks blur together
6. **Medium adaptation**: 2D preserves silhouette and color blocks; 3D emphasizes volume and material differences; realism checks whether tailoring and wearing are believable

Usually improve the one item that most affects recognition first; there is no need to enlarge the silhouette, raise saturation and add accessories at the same time. Personality constrains choices, not physical features: cautious does not have to be skinny, tough does not have to be square-faced. On-the-spot tension, glaring and bending over belong to shot performance, not assets.

- **Identity readable within 3 seconds of appearing**: main characters in serial short dramas and motion comics must, within the 3 seconds of their first appearance, make the audience recognize their situation and identity through silhouette, class markers in clothing, occupational traces or one signature accessory; do not rely on caption bars to explain.
- **Layer surface-versus-hidden contrast by state**: when a character has a "public identity vs hidden trump card" or a surface-versus-hidden contrast, the normal-state sheet draws only the public identity's appearance, at most leaving one detail hint that does not steal the scene (old calluses on the knuckles, pressure marks on the cuff, an old object unfitting their class); after the trump card is revealed, build the look as a separate variant, and do not stack the two layers of identity on the same normal-state sheet.
- **Separate main colors in motion comics, keep effects out of the normal-state sheet**: non-realistic motion comics rely heavily on hair color, primary and secondary color blocks and silhouette for recognition, so recurring characters' main colors must not clash; glow, aura and effects when abilities trigger are left to specific shots or variant states, and are not drawn on the normal-state character sheet.

**When two people look alike**, first do "who is who": separate the two by visible differences such as mass, clothing and standing position, and declare in both the assets and the prompts that they are not confused or swapped. This is the place where faces are most easily swapped.

**Animals** adapt to the established body structure and natural posture; do not grow extra organs because of a template.

For face-feature vocabulary, identity-versus-state wording, relative body scale and wardrobe construction, use the standalone `character-design` skill.

### Scenes

First have the **spatial master**, then talk about framing. The master fixes the complete boundary, structure and relationships of the location; sub-areas take only a part of the master.

1. List the entering, staying, interacting and leaving that must happen in this scene, and find the tasks the space must bear
2. Fix the space with stable anchors: entrance, windows, counter, stairs, terrain boundaries; give distinguishable names to multiple doors and windows
3. Write the adjacency, opposition, connectivity and height difference of the anchors, then place ordinary furnishings, keeping the necessary quantity and scale
4. Check the main action path: furniture must not block the necessary route, and do not add doors out of nowhere for camera convenience
5. Name parts of the master as sub-areas, recording boundary, parent and inherited furnishings
6. When real damage, furnishing movement or weather effects occur, record a separate state; objects outside the frame continue to exist

Write relationships with anchors ("the entrance faces the counter, a long table under the side window, enough room between the table and the counter for two people to pass"), and use left/right without a reference point sparingly. Changing the framing must not turn the original long table into a more photogenic round table. **One image allows only one location**; when the location is too wide, declare "only this part appears in this segment".

For landmark naming, sub-area inheritance, traversal, scene states and reframing geometry, use the standalone `environment-design` skill.

### Props

1. Extract the established function: what the audience must recognize, how the character must use it, which state change drives the event
2. Derive the structure backward from the use action: grip positions, opening/closing relationship, connection method, visible information area, necessary scale
3. Choose a material and craft compatible with the era, environment and operation
4. Put wear marks where there is a reason: buttons often pressed, edges often held; do not spread scratches evenly over everything
5. Write the complete state and the necessary changed state clearly, keeping the rest consistent

First check whether it has already appeared in a character's look or scene furnishings, and inherit the same design. Write passwords, inscriptions and seals only when the plot has given them; the content of an unknown letter must not be filled in as an answer by the art. The prominence of an object follows the reveal timing; do not expose evidence that should stay hidden ahead of time.

For prop dimensions, construction derived from use, grip/hand geometry, localized wear and persistent details, use the standalone `prop-design` skill.

### Groups

First fix the common items: identity, clothing era, material and craft, color range, relationship to the subject; then pick samples that cover the real differences (age, mass, duty clothing). For members of a small group who must be recognized consistently, give stable identifiers and individual assets; for a large group, define only the allowed appearance range, and do not let three samples become the full plot headcount.

## 4. How to design the sheet

The three types of sheets each handle one thing; mixing them pollutes each other: **the character sheet delivers only identity, the location sheet only space, the prop sheet only the object.** Asset images are references for long-term cross-shot use, not the first frame of a particular shot; one asset set has one fixed version, and every shot in the film references the same image.

### Character sheet

Default layout: one horizontal sheet with a head close-up, a front full body, a right-side 90° full body, and a back full body. Design points:

- Multiple panels are the same identity and the same state; changing the angle is still the same person.
- Give two close-ups: one expressionless, one smiling, **the same teeth and jaw**, otherwise a smile turns them into another person.
- Use a seamless neutral gray background and soft, even diffuse light for realism and 3D; use a flat background matching the art style for 2D. Do not write "studio", lest equipment and key light be drawn into the image.
- **No rim light on the sheet.** That ring of light will be carried into every shot, and the character will no longer respond to real light sources.
- **Hands empty.** A prop born in the sheet will never be set down; every prop is an independent asset.
- A single-case trick for when a face has already been swapped: remove the head from the full-body panels so the close-up becomes the only source for the face. By default do not do this; if used, state the exception in the layout notes.

### Location sheet

- Use a wide 3/4 view, not frontal; frontal cannot read volume, and changing the camera position changes the room.
- Leave a grabbable anchor (a pillar, a lamp, a crooked chair) so blocking has something to hang on.
- **One light logic**: one key light, one shadow direction.
- No people, no weapons; real surfaces (rust, cracks, tape, oil stains, water marks).

### Prop sheet

- Use the language of product photography: neutral gray background, soft even light, real materials.
- Text has only two legitimate treatments: give exact copy with font, weight and color; or write it blank with no brand. A vague "add text" will smear; a brand name written out will be drawn on.

### The sheet does not own the shot's light and grading

The sheet delivers identity, structure, inherent material color and surface. The light type, color cast and depth of field on the sheet must not be inherited by shots — the product light of a prop sheet cannot be used as scene light. Light and grading are left to the specific shot; the standalone `lighting-and-color` skill covers the shot lighting method, and `visual-style` owns the enduring art direction.

### Short image prompts, long video prompts

An asset image is "one surgical operation": one prompt solves one goal; only the video prompt writes in the space, light and performance. Writing asset images the way you write video dilutes the instruction. The aspect ratio is determined by "what must be fully shown": the character sheet fits the full body, the location sheet fits the volume, the prop sheet shows the structure clearly. For model selection follow the project `AGENTS.md`; when in-frame text, multi-reference editing or a wide aspect ratio is needed, first check whether the current model supports it.

## 5. Reference responsibilities and priority

| Reference | Owns | Does not own |
|---|---|---|
| Character | Face, body, age, proportions, clothing, unique anchors | Camera position, composition |
| Location | Architecture, materials, geography, landmarks, light direction | Camera angle, framing, cropping |
| Prop | Shape, scale, material, state | Where it is placed in frame, who holds it |
| Vehicle | Model, paint, license plate, doors, damage | Camera position and camera movement |
| Style | Texture, tone, grain, grading | Identity, blocking, action, optics, light |

Priority is fixed: **identity > space and action > optics and light > style**. A location reference does not override the shot's camera position; a style reference does not override identity, blocking and light.

**A reference image is the truth of identity; text only supplements the anchors this shot needs.** A long appearance description will compete with the reference image and end up averaging out, becoming less and less alike. Keep only one source for a face.

Inspect actual reference pictures with `view_reference` before assigning responsibilities or diagnosing conflicts; viewing is read-only and separate from binding generation slots. The standalone `reference-analysis` skill covers observed facts versus unknowns, sheet annotations and conflict fixes, and `reference-binding` covers selector and structured-role choices; `protocol/mentions` and `protocol/gen-node` own the reference grammar and node input roles.

## 6. Ten tests, adoption and acceptance

A pretty sheet proves nothing; an asset only counts if it survives in motion.

**Ten tests**: different actions, different shot sizes, different locations, generate ten times, and all ten are recognizable as the same person. Test the character together with their location. Add four pressures for the character: **crying, laughing, speaking, making a phone call** — a calm close-up is the most alike and also the most deceptive. Testing is generation, and every batch must ask the user first; you can test 3 times first, and fill up after passing.

If it breaks, revise the wording first; **rebuild the asset only when the same problem appears a second time**.

Tick the acceptance items one by one:

- [ ] Identity and structure correct
- [ ] Body complete: not cropped at the head, not truncated at the body, not cut at the feet
- [ ] Panel or view order and state consistent
- [ ] Spatial layout traversable
- [ ] No smuggled subject (no room in the character sheet, no person in the location sheet)
- [ ] Plot cross-check: the character can do the actions in the script, the scene is traversable, the props are usable

Keep test records: action, shot size, location, pass count; the conclusion is one of three: **pass / revise wording / rebuild**.

**Connecting asset generation nodes to entities**: entities live in the global Library (`entities/**/*.xml`) and are visible from every canvas. Follow `protocol/gen-node` and `protocol/mentions` for node and reference grammar. Author each reference-sheet `<image-gen>` node with `@{<entity>#desc}` (or `@{<entity>/<variant>#desc}`) in `<prompt>` instead of pasting raw description prose. When generating a non-default variant that must stay on-model with `default`, add `<ref role="reference-image" target="<entity>/default#image" />` in `<inputs>` (structured targets are unbraced semantic addresses). Never treat ordinary node adoption as writing to `entities/**/*.xml` — only an explicit save-to-entity step imports an independent copy into `media/imports/` and updates the variant's `<media>` list. To reuse a result in another canvas, promote it into the variant and reference the entity; do not copy the node.

**After adoption**: store adopted and candidates separately; video references only the asset's identity, space, structure and inherent color, and does not reproduce the sheet's background, light, grid or number of views; record the version and impact scope, so that when revising you know which segments must be redone along with it.

## 7. Revising assets and variants

**Change only the changed part.** Re-rendering the whole sheet sends the identity through the model once more and degrades it; if the second version still looks alike, the fifth version has become another person.

**A variant is changed from the previous state, not rebuilt from the master.** The master serves only as an identity reference; outfit changes, wounds and soiling are changed from the image of the most recent state. Degradation only accumulates and never rolls back: the injuries, dirt and damage of the previous scene must be carried over.

**Which reference image the variant is written against**: first determine which state the referenced image is in, then write the complete differences relative to it — injuries and damage that remain valid must be written, otherwise the model restores them by default. Example: scene 2 left sleeve torn, scene 4 badge fallen off, scene 6 changing clothes. When scenes 4–5 reference the base image, write "the tear on the left sleeve is kept, the chest badge is missing"; writing only "remove the badge" will restore the sleeve along the way. Changing clothes in scene 6 can undo clothing damage, but cannot heal the coexisting wound on the back of the hand. One image represents only one state; merge and reuse when adjacent states look exactly the same.

**How much change stops being retouching**: change only one place, everything else unchanged → retouching; change two or more places, or touch composition, identity or shot size → go back to generation and rebuild the whole sheet. Retouching is written in four lines:

1. One-sentence goal
2. Change only: this one place, described precisely
3. Strictly keep: face and identity, hair, mole and accessory positions, pose, composition, clothing and props, background, light direction, grading, grain
4. Write the one changed place again, ending with "everything else exactly the same"

Change only one theme at a time. **The face is a no-touch zone**: do not reshape, beautify, smooth skin, slim the face, change age or relight — smoothing the face flat just by changing a coat is the most common accident.

**Give a new state a new name; do not overwrite the old file.** Name according to the project `AGENTS.md` (default `character-state-version`); day, night and rain in the same space are each a separate asset.

State-design wording lives in the standalone `character-design`, `environment-design` and `prop-design` skills; Library entity/variant storage, templates and sheet-node wiring live in `asset-design`.
