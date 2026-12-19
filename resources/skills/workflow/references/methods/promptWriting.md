# Prompt writing

Sentence-level rules for any generation prompt in S4 (video, asset images). Block arrangement and tags follow the model's format rules and are not covered here.

This method owns sentence-level prose rules: executable verbs, measurable facts, constants, context isolation, positive phrasing, trigger-word swaps, length, and the pre-delivery scan. Model-specific block/key syntax and source-versus-compiled examples live in the `video-prompting` skill and format files; the prompt-help editing contract and image reference forms live in the `image-prompting` skill; choosing references, selectors, and input roles lives in the `reference-binding` skill and `protocol/mentions`. Load those directly only when that layer is in scope; they are conditional pointers, not recursive prerequisites.

## 1. Two kinds of material: executable verbs and measurable facts

Put only two kinds of material in a sentence; adjectives and nested clauses get averaged away.

- **Verbs** use visible ones: stand, face, look, hold, walk, raise, touch, lean, breathe, drip, fall, slide, press, turn, open, close, enter, lean against.
- **Position and quantity** use checkable units: within 1 meter, left third of the frame, foreground/midground/background, hip height, eye height, 0:03, one step, two people, three visible people.
- **One action per sentence**; three actions in one sentence each come out half done.
- **Turn psychology into visible behavior**: "she does not look at him, jaw tight", not "she is angry". For performance beats use the `performance-direction` skill for action-to-body mapping.
- **Name characters only inside spoken dialogue.** Media models read a name or literal-meaning nickname outside quotes as scene text or a visual cue, so describe a character by the bound reference plus one fixed visual anchor phrase (hair, outfit, build), reuse it verbatim across shots, then refer by pronoun or visual role (`她`, `红衣女子`); a bare character reference compiles without the name, and using a character's `#name` outside quoted dialogue warns. Nicknames with literal meaning or diminutives (`小X`) never appear outside dialogue.
- **Each piece of information appears only once**; two facts cancel (back to the door and facing the door), and the model can only choose one. Do not add "cinematic, atmospheric, premium, blockbuster texture"—it only makes the image muddier; for texture write specific light, material, and grain.
- **Literal visual language**: write only what the camera can see; no metaphors, similes, idioms, chengyu, or literary epithets, and every noun must belong in frame; replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with concrete visible choices (quoted dialogue is exempt). See the [image-prompting mapping table](../../../image-prompting/SKILL.md#literal-visual-language).

Concrete nouns, measurable quantities, micro-events, material behavior, and sound-light timing carry a thin sentence: hit at least three of the five in each block; modifiers alone only make it longer.

## 2. Constants: pin once, paste verbatim

A constant is text identical character for character across two or more prompts: style text, appearance description, spatial map, lighting contract, timbre, common lock sentences. Each constant appears only once within one prompt; when reused across shots or clips, the copy matches the source exactly. Do not write synonymous variants: mixing "fully matches the reference", "highly faithful", and "consistent with the reference" makes the model resample from new wording each time, and the face changes by the second shot.

Write semantic `@{...}` references in the prompt source and let the compiler render model-native markers; never hand-write those markers. `video-prompting` owns source-versus-compiled distinction and model syntax; `reference-binding` owns reference and input-role selection. Style guidance goes into asset image prompts through the Library style entity reference (`@{<style-id>}` or an image-type style variant) ([asset image prompt structure](formatRules/assets.md)); never paste the style text and never use a canvas style card or note. Video prompts do not paste the style because the already-fixed reference images carry it; only the one video with no reference images at all references the style entity at the start. A constant is a function, not a spell: identity can be locked with a fixed lock sentence or through the role sentence of each reference ("this provides only this face, not the camera position"); either works, the function cannot be empty.

## 3. Context isolation: every prompt is a sealed file

The model has no prior context. A word pointing to earlier text brings in the people, objects, and location of that shot.

- Do not put in the body: **before, again, same as just now, continue, continue from the previous shot, same as above, as previously stated**. To continue, write the required state out in full.
- Attach only references that appear in this shot; every referenced item must appear in this shot; the same reference appears only once in the list (duplication makes generation refuse to start). Choose selectors and input roles with `reference-binding` and `protocol/mentions` when that layer is in scope.
- Scene numbers, episode numbers, script headers, and revision notes stay in the working document and do not enter the body; mixed-in annotations are drawn by the model.
- Write the complete opening state for every clip: at second 0, where everyone is, which way they face, and what is in their hands. When continuing an adopted opening image or previous clip, derive that opening state from the inspected actual frame or sampled ending (use `shot-continuity` or `narrative-continuity` when that state layer is in scope); this section covers only writing the sealed prompt text.

## 4. Write positive states

**Do not write negative main clauses in descriptive body text.** A negative sentence does not tell the model what to do, and the concept it names is still retrieved—"no music" looks for music, "no CG feel" brings CG in. Write what should be seen: "no music" → "Only diegetic sound: wind, breathing, gravel underfoot."; "no subtitles" → "The image fills the frame with image content only."; "no extra fingers" → "There are only two hands in the image, both belonging to the same person, coming out of the same cuff." Use positive declarations to fix the count of countable items: "there are only two people in the image", "there is only one door".

## 5. Negatives: three forms, split by lane

Rewrite into positive sentences first; only what cannot be rewritten goes into negatives. Three forms, **use only one per film**:

| Form | When to use | How to write |
|---|---|---|
| No block (default) | The vast majority of shots | Write everything as positive sentences and count declarations |
| Local lock | There is already a positive sentence and only one known failure needs supplementing | The negative sentence follows its positive sentence, such as "the camera is fixed. No pan, no push, no zoom." |
| Named negative block | The same symptom repeats in three or more shots, or risks can be listed clearly (count, body part, light source, text) | Separate block at the very end, phrases separated by "·", listing only problems that actually occurred in this film |

- **The condition for opening a block is "the same symptom repeats in three or more shots".** Fix a one-shot problem with a positive sentence; pasting dozens of generic prohibitions means the model reads only the last screen.
- **Split by lane**: video body text avoids negatives; asset images and retouching can name prohibitions ("do not change the face, do not smooth skin"). One project can have two policies.
- Fixed lighting failures (flat light, beauty fill, studio key light, plastic highlights) go only in the constraint position, not in the descriptive lighting body.
- When the model has no separate negative parameter (such as MiniMax H3), write the negation as prose at the end of the description.

## 6. Easily mis-triggered words

These words have their own bias in the model; replace them before writing:

| Don't write | What the model will do | Change to |
|---|---|---|
| soft, gentle, softly (any block, including sound) | soft light, soft focus, soft shadows | low, light, small, faint |
| glow, halo, starburst, light streaks | adds bloom and light spots | rim light, highlight points, sharp edges |
| light beam, god rays, Tyndall effect | volumetric light shafts | hard side light through floating dust |
| tears, glistening tears, wet eyes | a face full of tears or sparkling eyes | dry eye surface, matte whites; if they really cry, write the position and amount of tears |
| aim, crosshair, line of sight (same sentence as the eyes) | an optical scope grows on the eye | point along the top edge of the barrel |
| violent shaking, large tilt, staring hard | uncontrolled shaking or exaggerated performance | give a value: "the frame is permanently tilted 6°, held to the last frame" |
| illustration, anime, game CG, 3D, impasto (in a realistic film) | pushes toward an illustration texture | live-action photograph, real materials, real wear |
| photo studio, softbox, rim light (in a realistic film) | draws studio equipment and edge light into the image | neutral gray background, soft directional light |
| fade in/out, dissolve, fade out, transition effects | adds a transition | hard cut |
| color names (in a black-and-white film) | tints the image | neutral black, bleached highlights |
| one language mixed mid-sentence with a full clause in another language | language confusion | keep only the fixed syntax the model requires; otherwise use a single language |

## 7. Length

Length depends on whether the information items are sufficient, not on padding to a word count. Image prompts are short: one asset, one goal, concise for the project language ([asset image prompt structure](formatRules/assets.md)); the longer it gets, the more the instructions are diluted. Video prompts are long: space, light, performance, and sound all need to be written, and each block carries real information. Chinese multi-shot clips of 30 seconds commonly run 3,000–5,000 characters; a single-shot clip commonly runs 2,000–3,000, and a significantly shorter prompt usually means one block was written as a single line.

Methodologically there is no upper limit, but a platform prompt character limit wins; check before starting. When over, delete optional details first, not the opening state, action, or light. Do not pad: expanding one language to match the character count of another only stuffs in adjectives while the information items are still missing. When the model has a hard character limit (such as MiniMax H3), the model's limit wins.

Write one full paragraph for the action timeline of each shot (commonly 200–400 Chinese characters): lock the camera position and composition at the start, include 2–5 visible micro-events with times within it, and put each cut on its own line. Do not split sentences one by one by time slice, which produces a running account where "the action is right, the camera drifts, and the light never changes". The quality ending is only one line and does not replace the description of camera, light, and physics: "the image is clear and sharp, colors are natural, the image is stable."

## 8. Scan before delivery

- [ ] The asset image prompt references the Library style entity (or its image-type variant) needed for its type ([asset image prompt structure](formatRules/assets.md)) and does not paste style text; the video prompt does not paste the style (except the one with no reference images at all, which references the style entity at the start)
- [ ] Each constant appears only once and matches the source character for character
- [ ] No context words (before, again, continue from the previous shot, same as above)
- [ ] Character names appear only inside quoted dialogue; characters are identified by their reference and fixed visual anchor phrase, then pronouns or visual roles
- [ ] No metaphors, similes, idioms, chengyu, or literary epithets; every noun belongs in the frame; abstract quality words are replaced by visible light, material, lens, or framing choices (quoted dialogue is exempt)
- [ ] The descriptive body has no negative main clauses; negatives use only one form; no mis-triggering words from section 6
- [ ] Every reference appears in this shot, and only once; selectors and input roles follow `protocol/mentions` and reference-binding guidance where in scope
- [ ] Cuts are written as absolute seconds, with no "then" or "next"; numbers, positions, and distances can all be checked in the final cut
- [ ] Model-specific syntax follows the matching `video-prompting` format rule; XML source uses semantic `@{...}` in `<prompt>` and unbraced addresses in `<inputs>` targets; compiled examples are not copied into source
- [ ] This text scan is not a visual review of generated media; inspect actual frames with the `visual-review` skill after an authorized generation
