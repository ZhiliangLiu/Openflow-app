# Prompt writing

Sentence-level rules for any generation prompt in S4 (video, asset images). Block arrangement and tags follow the model's format rules and are not covered here.

This method owns sentence-level prose rules: executable verbs, measurable facts, constants, context isolation, positive phrasing, current trigger-word priors, and length. Model syntax and compiled examples live in skill `video-prompting`; image reference forms, editing contract, character naming, and the literal visual language table live in skill `image-prompting`; reference syntax and input roles live in skills `protocol/mentions` and `protocol/gen-node`. Load them directly only when in scope; pointers are conditional.

Before handing off a prompt, run `check_creative_document` on its node file, or pass the unsaved prompt as `text`. It finds character names outside dialogue, wording that points to another clip, cut times that do not increase, the fixed trigger words of section 6, and a prompt over `maxCharacters`, so do not search for those or count by hand.

## 1. Two kinds of material: executable verbs and measurable facts

Put only two kinds of material in a sentence; adjectives and nested clauses get averaged away.

- **Verbs** use visible ones: stand, face, look, hold, walk, raise, touch, lean, breathe, drip, fall, slide, press, turn, open, close, enter, lean against.
- **Position and quantity** use checkable units: within 1 meter, left third of the frame, foreground/midground/background, hip height, eye height, one step, two people, three visible people.
- **One action per sentence**; three actions in one sentence each come out half done. Between two people `hug`, `hold`, or `lean` needs the contact written out (skill `video-prompting`).
- **Turn psychology into visible behavior**: "she does not look at him, jaw tight", not "she is angry"; performance-to-body mapping is in skill `shot-craft`. Character naming, anchor phrases, and reference wording follow skills `image-prompting` and `protocol/mentions`.
- **Each piece of information appears only once**; two facts cancel (back to the door and facing the door), and the model can only choose one. Do not add "cinematic, atmospheric, premium, blockbuster texture"—it only makes the image muddier; for texture write specific light, material, and grain. Medium phrases that name an identifiable look (`写实电影画风`, `35mm film`) belong in the style short cue (`references/globalStyle.md` section 2).
- **Literal visual language**: follow skill `image-prompting` section "Literal visual language" for what the camera can see and how to rewrite figurative phrases in image and video prompts.

Concrete nouns, measurable quantities, micro-events, material behavior, and sound-light timing carry a thin sentence: hit at least three of the five in each block; modifiers alone only make it longer.

## 2. Constants: pin once, paste verbatim

A constant is text identical character for character across two or more prompts: style text, appearance description, spatial map, lighting contract, timbre, common lock sentences. Each constant appears only once within one prompt; when reused across shots or clips, the copy matches the source exactly. Do not write synonymous variants: mixing "fully matches the reference", "highly faithful", and "consistent with the reference" makes the model resample from new wording each time, and the face changes by the second shot.

Style guidance goes into asset image prompts through `@{<style-id>}`, which expands the style entity's short cue (`references/methods/formatRules/assets.md`); never paste style text or the `bible` lines. Video prompts inherit the style from fixed reference images; only a video with no reference images at all references the style entity at the start. A constant is a function, not a spell: identity can be locked with a fixed lock sentence or through the role sentence of each reference ("this provides only this face, not the camera position"); either works, the function cannot be empty.

## 3. Context isolation: every prompt is a sealed file

The model has no prior context. A word pointing to earlier text brings in the people, objects, and location of that shot.

- Do not put in the body: **before, again, same as just now, continue, continue from the previous shot, same as above, as previously stated**. To continue, write the required state out in full. `check_creative_document` finds only fixed phrases such as `same as above`, so read for single words such as `before` and `again`.
- Attach only references that appear in this shot; every referenced item must appear in this shot; the same reference appears only once in the list (duplication makes generation refuse to start). Reference forms, selectors, and input roles follow skills `image-prompting`, `video-prompting`, and `protocol/mentions`.
- Scene numbers, episode numbers, script headers, and revision notes stay in the working document and do not enter the body; mixed-in annotations are drawn by the model.
- Write the complete opening and ending state for every clip: at second 0 and in the last second, where everyone is, which way they face, what is in their hands, and who touches whom. When continuing an adopted opening image or previous clip, derive that opening state from the inspected actual frame or sampled ending using skill `continuity`; this section covers only writing the sealed prompt text.

## 4. Write positive states

**Write descriptive body text as positive states.** A negative sentence does not tell the model what to do, and the concept it names is still retrieved—"no CG feel" brings CG in, and "no extra fingers" suggests extra fingers. Write what should be seen: "no subtitles" → "The image fills the frame with image content only."; "no extra fingers" → "There are only two hands in the image, both belonging to the same person, coming out of the same cuff." For sound, write the positive state: "Only on-location ambience and diegetic sound: wind, breathing, gravel underfoot." Use positive declarations to fix the count of countable items: "there are only two people in the image", "there is only one door". For MiniMax H3, the non-diegetic score field `non_diegetic_music: N/A` is format syntax owned by `references/methods/formatRules/minimaxH3.md`.

## 5. Negatives: one default and one exception

Default: rewrite descriptive body text as positive states and count declarations; for an asset image, "the space stands empty and still" replaces "no people". Exception: only what cannot be rewritten becomes a negative. Put it in the model's dedicated negative field when the schema has one; without that field, write it in the body only where the active format file under `references/methods/formatRules/` requires a fixed exclusion. Retouching may name prohibitions ("do not change the face, do not smooth skin"). Fixed lighting failures (flat light, beauty fill, studio key light, plastic highlights) go only in that constraint position, not in the descriptive lighting body.

## 6. Observed trigger-word priors

The table records current observed model priors, not timeless laws; recheck them against the active model, its schema, and the active format file, and keep your own trigger-word log in the production notes. `check_creative_document` reports the fixed words among them (`softly`, `glow`, `god rays`); the rest, such as `soft` or a color name, depend on the film and the sentence. Replace them when the active model shows the bias:

| Do not write | Observed model behavior | Change to |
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

Length follows the information each block needs, not a word count. The cap, the length to aim for, and whether times may stand inside a shot come from the active format file under `references/methods/formatRules/` (`generic.md` when the model has none); the active schema or platform limit wins. Image prompts are short: one asset, one goal, concise in the project language (`references/methods/formatRules/assets.md`); padding dilutes the instructions. In a video prompt space, light, performance, and sound each carry real information, within the cap; a block cut to one line usually lost something the model then invents.

When over the active schema limit, delete optional details first—not the opening state, ending state, action, or light. Do not pad: expanding one language to match another language's character count only stuffs in adjectives while the information items are still missing. Write the action of each shot as one connected passage: lock the camera position and composition at the start, then 2–5 visible micro-events in playback order. Do not split it sentence by sentence into time slices unless the format file asks for time spans, because that produces a running account where "the action is right, the camera drifts, and the light never changes". A quality closing line is only one line and does not replace the description of camera, light, and physics: "the image is clear and sharp, colors are natural, the image is stable."
