# Asset design

The consistency ceiling of a video is set by its assets, not by its prompts. This document covers: **what is worth making into an asset, how to derive designs from the story, how to design sheets, how responsibilities are divided among references, how to test, and how to revise**.

Assets own only intrinsic color and surface: the inherent colors and textures of clothing, hair, walls and props; the lighting and color grading within a shot do not belong to assets.

When not to read this document: existing assets are enough and can be reused directly; a single shot with no reference and no need for cross-shot consistency; pure text-to-video. This method does not require character biographies or concept books, and does not draw viewpoints that will not be used.

## 1. Identification: what becomes an asset

**All three must hold at once**: actually in frame, participates in visible action, needs reuse or separate reference.

Do not create a separate asset for: people or objects only mentioned in dialogue; incidental decoration and background passers-by; voice-only characters (keep only the voice identity, with no portrait); momentary expressions, turns and partial close-ups.

- **A key prop is defined by its use, not by an action.** A cup being picked up does not automatically become an asset; it becomes one only when the story uses it to convey information, trigger an event or complete a key interaction, and it will be reused later.
- **When to create variants**: costume changes, persistent injuries, obvious soiling or damage, body changes, loss of a fixed object — only when they affect later recognition. Record them along the story as "original state → triggering event → new state → duration". Do not create variants for momentary emotions.
- **When a location gets its own asset**: repeated use of the same location, closer framing, characters moving between areas — all need only one spatial master plus sub-areas; record a separate state only when actual damage, furniture movement or weather change occurs. Do not force-merge locations just because they are in the same building, and do not redo one just because the camera position changed.
- **Classify groups first**: a single unnamed person, a small group with a definite count, or a larger group. Record story headcount and design sample count separately.
- **Single-episode characters**: people who appear in only one episode, with a face and a role, do not enter the asset library. If they appear in two or more segments, make one single-episode reference image (named with the episode number, for example "客户-第1集" [Client-Episode 1]) to guarantee that those segments show the same face; if they appear in only one segment, do not make an image, and describe their appearance in text in the prompt. Count the segments only after segmenting is decided: the asset table is written before segmentation, so mark single-episode characters as "to be determined after segmentation" first, then update the asset table to the actual segment count after segmentation, leaving no "to be determined". Characters who will also appear in later episodes are not single-episode characters; treat them as regular characters.
- **Numbers in frame**: for on-screen numbers such as phone numbers, license plates, door numbers, building numbers and order numbers, use the same spelling throughout the script, asset table and prompts; Chinese characters and Arabic numerals count as two spellings ("四零三" and "403"), so pick one.
- **Voice characters**: characters who appear only as off-screen voice or narration keep their voice identity, dialogue source and voice description (age and accent, pitch and timbre, speed and manner of speech, how emotion changes). Dialogue does not imply an external voice sample is required: when the model supports native voice, the confirmed text description of the voice is enough.

## 2. Inventory and the asset table

While taking inventory, do four things along the way: merge aliases for the same identity; record the source (scene, event, segment) and scope of use; mark which items already exist in the original text and which are proposals; mark which already have usable old images. If an old image is genuinely readable and sufficient, reuse it directly and do not redo it for a uniform layout. Do not declare the whole film ready just because the first segment is prepared.

The asset table can be merged into an existing production document; keep at least the following for each item:

| Field | Content |
|---|---|
| Identifier and name | Stable ID, name |
| Type and state | Character / location / prop; master or variant |
| Source and scope | Scene, event, segment, or designated design use |
| Anchors and invariants | Appearance or structural anchors; what must be preserved and what may vary |
| Existing files | Actual location; write "missing" if missing |
| This pass | Reuse / add image / create variant |
| Status | To design / to generate / to accept / adopted |

Compress each design into one sentence: **object identity, recognition anchors, structural relationships, current state, permitted variation**. Keep the derivation in the asset entry; do not stuff whole paragraphs into generation prompts.

## 3. Design: deriving from story facts

The entry point is not "fill in every appearance field for every person"; it is **what the audience must recognize and what the character actually has to do**. Work through three layers:

| Layer | Find in the material | How to use it |
|---|---|---|
| Facts | Established age, appearance, clothing, objects, injuries, space, events | Inherit directly; keep the source |
| Constraints | Era, region, medium, identity relationships, ways of acting, limits of ability | Rule out incompatible options; do not expand them into new backstory |
| Proposals | Silhouette, structure, color scheme and material that must be added for recognition, action or production | Mark them as proposals with reasons; do not add abilities, secrets or plot clues |

Keep one sentence of rationale for each design ("short hem: supports the already-written climbing, proposal").

### Characters

Start with one sentence stating the character's function in the current scene ("leads the way but refuses to hand over the key"); do not decide appearance by good or bad. Then derive in order, so each step explains the previous one:

1. **Behavioral needs**: whether they run, climb, hide, sit for long periods or perform fine manipulation; whether the hem, cuffs, shoes and carry positions support it
2. **Recognition at a distance**: proportions, silhouette, hairstyle or head features, recognizable at commonly used shot sizes
3. **Recognition up close**: a small number of stable facial, skin or hair features; do not build identity by piling on jewelry and scars
4. **Identity and environment**: clothing layers, craft and wear consistent with the era, way of life and local environment
5. **Relationships in the same scene**: view people who often share the frame side by side; check whether silhouettes, mass, lightness and color blocks blur together
6. **Medium adaptation**: 2D preserves silhouette and color blocks; 3D emphasizes volume and material differences; realism checks whether tailoring and wearing are believable

Usually improve the single item that most affects recognition first; there is no need to enlarge the silhouette, raise saturation and add ornaments all at once. Personality constrains choices, not body features: caution does not require thinness, toughness does not require a square face. In-the-moment tension, glaring and bending over belong to shot performance and do not go into the asset.

- **Identity readable within 3 seconds of appearing**: for main characters in serialized short dramas and comic dramas, the first 3 seconds of their first appearance must convey their situation and identity through silhouette, class signals in clothing, traces of occupation or one signature accessory, without relying on caption bars to explain.
- **Layer public-versus-hidden contrast by state**: when a character has a "public identity vs hidden card" or a surface-versus-inside contrast, the default sheet draws only the public-identity appearance, with at most one detail of foreshadowing that does not steal focus (old calluses on the knuckles, a crease in the cuff, an old object out of keeping with their class); create a separate variant for the look after the hidden card is revealed, and do not stack both layers of identity on the same default sheet.
- **Keep comic-drama key colors distinct; effects do not go on the default sheet**: non-realistic comic dramas rely heavily on hair color, primary and secondary color blocks and silhouette for recognition, so regular characters' main colors must not collide; glow, aura and effects when a power triggers are left to specific shots or variant states and are not drawn into the default character sheet.

**When two people look alike**, first solve "who is who": separate them with visible differences in mass, clothing and stance, and declare in both the assets and the prompts that they are not mixed up or swapped. This is the most common place for faces to swap.

**Animals** adapt to their established body structure and natural posture, and do not grow extra organs from a template.

### Locations

Establish the **spatial master** first, then discuss framing. The master fixes the complete boundaries, structure and relationships of a location; sub-areas take only a part of the master.

1. List the entrances, stays, interactions and exits that must happen in this scene, and identify the tasks the space must support
2. Fix the space with stable anchors: entrances, windows, counters, stairs, terrain boundaries; give distinguishable names to multiple doors and windows
3. Write the adjacency, relative position, connectivity and height differences of the anchors, then place ordinary furnishings, keeping the necessary quantity and scale
4. Check the main action paths: furniture must not block mandatory routes, and doors must not be invented just to make camera movement easier
5. Name parts of the master as sub-areas, recording boundaries, parent and inherited furnishings
6. Record a separate state for actual damage, moved furnishings or weather effects; objects outside the framing continue to exist

Write relationships with anchors ("the entrance faces the counter, a long table sits under the side window, and the gap between the table and the counter is enough for two people to pass"), and use unreferenced left and right sparingly. When changing the framing, do not replace the original long table with a more photogenic round table. **One image may contain only one location**; when a location is too wide, declare that "only this part of it appears in this segment".

### Props

1. Extract the established function: what the audience must recognize, how the character must use it, and which state change drives the event
2. Derive the structure backward from the action: grip positions, opening and closing relationships, connections, visible information areas, necessary scale
3. Choose materials and craft compatible with the era, environment and operation
4. Put wear in places with a reason: buttons that are pressed often, edges that are gripped often; do not spread scratches evenly over everything
5. Write the complete state and the necessary changed states clearly, keeping everything else consistent

First check whether it has already appeared in a character's look or a location's furnishings, and reuse the same design. Write passwords, inscriptions and seals only when the story has already provided them; the contents of an unknown letter must not be filled in by art as the answer. An object's prominence follows the timing of its reveal; do not expose evidence that should stay hidden ahead of time.

### Groups

Fix the shared items first: identity, clothing era, materials and craft, color range, relationship to the main subject; then pick samples that cover real differences (age, mass, duty clothing). In a small group, give stable markers and personal assets to each person who must remain recognizable; for a large group, define only the range of appearances allowed, and do not let three samples become the story's entire headcount.

## 4. How to design sheets

The three kinds of sheets each own one thing; mixing them contaminates each other: **a character sheet delivers identity only, a location sheet delivers space only, a prop sheet delivers the object only.** Asset images are references reused across shots long-term, not the first frame of a particular shot; one asset set has one fixed version, and every shot in the film references the same image.

### Character sheets

Default layout: one horizontal sheet with a head close-up, front full body, right-side 90° full body and back full body. Design points:

- The multiple panels are the same identity in the same state; changing the angle still shows the same person.
- Make two close-ups: one neutral and one smiling, with **the same teeth and jaw**; otherwise the character changes when they smile.
- For realistic and 3D work, use a neutral gray seamless background and soft, even diffuse light; for 2D, use a flat background that matches the art style. Do not write "photo studio", lest equipment and key light be drawn into the image.
- **No rim light on the sheet.** That ring of light gets carried into every shot, and the character stops responding to real light sources.
- **Hands empty.** A prop born in the sheet can never be put down; every prop is a separate asset.
- Single-case trick when a face has already changed: remove the head from the full-body panel, making the close-up the only source for the face. Do not do this by default; when you do, state the exception in the layout description.

### Location sheets

- Use a wide 3/4 view, not a front view; a front view does not read volume, and changing the camera position changes the room.
- Leave one graspable anchor (a pillar, a lamp, a crooked chair), so blocking has something to attach to.
- **One light logic**: one key light source and one shadow direction.
- No people, no weapons; real surfaces (rust, cracks, tape, oil stains, water marks).

### Prop sheets

- Use the language of product photography: neutral gray background, soft even light, real materials.
- There are only two legitimate ways to handle text: give exact copy with font, weight and color; or leave it blank and unbranded. Vague "add text" comes out mushy; a brand name written in the prompt will be drawn on the object.

### Sheets do not own shot lighting or color grading

A sheet delivers identity, structure, intrinsic material color and surface. The light pattern, color cast and depth of field on the sheet must not be inherited by shots — the product light of a prop sheet cannot serve as scene light. Leave light and color grading to the specific shot.

### Image prompts are short, video prompts are long

An asset image is "one surgery": one prompt solves one goal. Only a video prompt writes space, light and performance all at once. Writing an asset image the way you write a video dilutes the instruction. Aspect ratio is determined by "what must be shown in full": a character sheet fits the whole body, a location sheet fits the volume, a prop sheet shows the structure clearly. Model choice follows the project `AGENTS.md`; when in-frame text, editing with multiple references or a wide aspect ratio is needed, first check whether the current model supports it.

## 5. Reference responsibilities and priority

| Reference | Owns | Does not own |
|---|---|---|
| Character | Face, body, age, proportions, clothing, unique anchors | Camera position, composition |
| Location | Architecture, materials, geography, landmarks, light direction | Camera angle, framing, crop |
| Prop | Shape, scale, material, state | Where it is placed in frame, who holds it |
| Vehicle | Model, paint, plate, doors, damage | Camera position and movement |
| Style | Texture, tonality, grain, color grading | Identity, blocking, action, optics, light |

The priority is fixed: **identity > space and action > optics and light > style**. A location reference does not override this shot's camera position; a style reference does not override identity, blocking or light.

**Reference images are the truth of identity; text only adds the anchors this shot needs.** A long appearance description competes with the reference image, and the result averages out, becoming less and less alike. One face has only one source.

## 6. Ten-run test, adoption and acceptance

A good-looking sheet proves nothing; an asset only counts once it survives in motion.

**Ten-run test**: generate ten times with different actions, shot sizes and locations, and recognize the same character all ten times. Test the character together with their location. Add four stress tests for characters: **cry, laugh, speak, talk on the phone** — a calm close-up looks the most alike and is also the most deceptive. Tests are generation; ask the user before every batch; you can test 3 times first and fill in the rest after passing.

When it breaks, revise the prompt first; **rebuild the asset only when the same problem appears a second time**.

Check each acceptance item:

- [ ] Identity and structure correct
- [ ] Body complete: head not cropped, body not cut, feet not cut
- [ ] Panel or view order and states consistent
- [ ] Spatial layout works for movement
- [ ] No stowaway subject (no room in a character sheet, no people in a location sheet)
- [ ] Story cross-check: characters can perform the script's actions, the scene works for movement, props are usable

Keep test records: action, shot size, location, pass count; the conclusion is one of three: **pass / revise prompt / rebuild**.

**After adoption**: store adopted assets separately from candidates; video references only the asset's identity, space, structure and intrinsic color, and does not reproduce the sheet's background, light, grid or number of views; record version and impact scope, so you know which segments must be redone when the asset changes.

## 7. Editing assets and variants

**Change only the part that varies.** Re-rendering the whole sheet passes the identity through the model again and degrades it; it may still look right in the second version, but by the fifth version it is a different person.

**Build a variant from the previous state, not from the master.** The master serves only as an identity reference; costume changes, wounds and soiling are edited from the most recent state image. Degradation only accumulates, never rolls back: the previous scene's wounds, dirt and damage carry over.

**Which reference image a variant is written against**: first determine which state the referenced image is in, then write the full difference relative to it — injuries and damage that remain in effect must be written, or the model restores them by default. Example: Scene 2 left sleeve torn, Scene 4 badge falls off, Scene 6 changes clothes. When Scenes 4–5 reference the base image, write "the left sleeve tear remains, the chest badge is missing"; writing only "remove the badge" lets the sleeve be restored along the way. The Scene 6 costume change can undo clothing damage, but cannot heal the coexisting wound on the back of the hand. One image represents only one state; merge and reuse adjacent states whose appearance is identical.

**How much change stops it being a retouch**: change one place with everything else unchanged → retouch; change two or more places, or alter composition, identity or shot size → go back to generation and rebuild the whole sheet. A retouch is written in four lines:

1. One-sentence goal
2. Change only: this one place, described precisely
3. Strictly preserve: face and identity, hair, mole and accessory positions, pose, composition, clothing and props, background, light direction, color grading, grain
4. Write the one changed place again, closing with "everything else exactly the same"

One theme per edit. **The face is untouchable**: do not reshape, beautify, smooth skin, slim the face, change age or relight — smoothing the face while changing a jacket is the most common accident.

**Give a new state a new name; do not overwrite the old file.** Naming follows the project `AGENTS.md` (default `character-state-version`); day, night and rain in the same space are each a separate asset.
