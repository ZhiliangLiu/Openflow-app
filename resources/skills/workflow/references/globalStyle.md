# Determining the style

**Style is not a word; it is a set of values on axes.** Selecting the style has one job: turn what the user gives into a point, write it as one fixed set of axis lines, and freeze it.

## 1. Model: style is an axis space

Every picture has a position on fourteen axes: Medium and craft / Period feel / Shape and line / Realism / Palette / Light and shadow / Material and texture / Body proportions / Space and composition / Information density / Camera language / Tone / Finish / Boundary. The stored text writes one axis per line, and an asset image prompt takes only the lines its type needs ([asset image prompt structure](methods/formatRules/assets.md)). The **boundary** axis governs which side the style drifts to, written positively—state what that side looks like, never "no X"—because the line is copied verbatim into asset prompts and "no 3D" would bring 3D into reference images and video. The **camera language** axis records only viewing-angle and shot-size habits (mostly eye level, many close shots, camera at human eye height), never in-shot movement; push, pull, pan, and track are per-prompt choices obeying the model's rules.

A specific film is one point in this space; a style word is a large region, and "make it look premium" is an unclear region. Anything the user gives—a word, title, image, adjective, or "that kind of feeling"—is a pointer, not a value; pointers differ in precision but are read the same way. **Follow the pointer, narrow the region to a point, then write that point as text.**

## 2. Three invariants

- **Single-value rule.** Each axis lands on one value; two values mean it is not settled, and "seven or eight heads tall" must land as "7 heads tall".
- **Observability rule.** Every value must be verifiable in the picture—you must be able to say what it looks like. "Cinematic restraint", "looks comfortable", and "Chinese-animation feel" fail; replace them with where the light comes from, how many colours are in the palette, and how faces are drawn.
- **Remove-the-pointer rule.** The final text must still hold after the original pointer is removed; otherwise it described the pointer, not a value.

## 3. The four translation steps

1. **Read.** Follow the pointer and read off as many axes as possible; an image yields more than a title, a title more than a word, and an adjective almost nothing.
2. **Fill the gaps.** For an unreadable axis, fill the most conservative executable value by professional judgement or ask (section 4).
3. **Converge.** Combine pointer, read values, and filled values into one point; read it back once and check the values can hold at the same time.
4. **Remove the pointer.** Delete the word, title, image, and director's name entirely and read again; if it still holds, the translation is complete.

## 4. What to ask

Ask only about an axis you cannot read where a wrong answer would make it a different film. The test: if answered wrongly, is it "another film" or "another detail"? Another film → ask; detail → decide yourself. So "who is it for" must be asked (a film for children and one for clients are different films), while "is the third palette colour ochre or brick red" is detail. This test does not depend on axis names.

Realistic or non-realistic will almost always make another film; if the user has not said, offer two versions on that axis (one realistic, one non-realistic) instead of guessing before the style is set. For the rhythm of asking and its exceptions (one at a time by default, three cases where several items may be listed, settling after asking twice), see [response style](responseStyle.md).

If the same axis has been asked twice and the answer is still "whatever": for a detail axis, land on the most conservative feasible value, explain why, and tell them they can overrule it; for an axis that would make another film, write two different text versions, describe in one sentence each what it looks like, let them pick one, and only then produce the one confirmation image. Do not ask a third time.

## 5. Two failures, two cures

A style can fail in two ways: **wobble** (the same block run several times gives different results—a stability failure) and **wrong** (several runs match each other but not what the user wants—a fidelity failure). Check both. Wobble has two causes: an axis is empty → fill the value; an axis landed on two values → delete one. Tell them apart by the size of change: detail changing (hue slightly off, more or less grain) is a missing item; the paradigm changing (realistic vs cartoon) is a conflict. The cure for conflict is subtraction; filling only makes both values harder and wobble worse.

## 6. Conflict and fusion are the same thing

Because style is an axis space, **conflict** is two values on the same axis (default: pick one; if you cannot, use the split strategies below), and **fusion** takes values on different axes separately, then sets the main axis and proportions. Fusion is not splicing two styles but assigning a source to each axis. Fusion must state proportions as observable sentences, not weight symbols: neon at half and neon only on the sign are different films. Write the per-axis assignment down in the same file and version it with the style text; unwritten, the next shot relies on memory and memory drifts.

When irreconcilable, split by the cheapest route: **partition** separate sections by time (section A / B) or by element (characters / environment); **layer** one main style section with an exception section on specified shot numbers that never mixes into the main section; **two versions** when the difference is too large—produce two versions for the user to choose from and do not force a third hybrid.

## 7. What it looks like when written

Once "Disney" is translated, it comes out roughly like the example below. The stored text prefixes each line with its axis name (section 10) so an image type can select lines; every item lands on a value, with no pointer and no negative sentence. Tone, period feel, realism, and information density are omitted here; add them per film. Write the final text in the project content language with plain observable descriptions and no model names, platform names, or source titles; keep style terms in that language and do not mix prose from another language. For a Chinese-language project, write the style text in Chinese. Keep required model syntax in model prompts as specified by the selected format. The English sample is an equivalent example; render it in the project content language when delivering.

```
Classic two-dimensional hand-drawn animation with cel shading. Closed black outlines, even line weight, rounded corners, continuous lines.
Single key light from the upper back left at 45 degrees; soft shadow gradients, darkest area stops at mid-gray, warm rim light on edges.
Palette: warm amber and cream as the base (about 70% of the frame), teal as an accent kept under 5%; skin tones light and even.
Characters: eyes about one third of the face, two highlights per iris, small round nose, limbs simplified with smooth lines,
expression range about twice that of a real person; animals anthropomorphic, upright, with human hands. Body 6.5 heads tall.
Background in soft watercolor, two depth layers (foreground sharp, background hazy), flat theatrical staging.
Camera: eye-level, frontal, camera at human eye height, mostly medium and close shots.
Finish: clean, single clear line, flat color blocks, tidy edges.
Boundary: always flat two-dimensional drawing; skin is flat color blocks; colors saturated and bright; facial features simplified, cartoon proportions;
smooth brushstrokes; gentle light-dark contrast, luminous shadows.
```

The text never mentions Disney and contains no "classic" or "premium", so it passes the remove-the-pointer rule; "no 3D, no low saturation" became "always flat two-dimensional drawing" and "colours saturated and bright". It corresponds only to the hand-drawn route; for 3D, replace the whole text rather than a few words.

## 8. Verification

Before each style image or rerun, follow [generation authorization](methods/canvasAndDelivery.md#3-keep-confirmation-authorization-and-adoption-separate). For text-only confirmation, skip generating the image. **Stability (optional).** Run the same text two or three times and check it lands on the same point; if unstable, change the text instead of rolling more and hoping.

**One confirmation image.** After the text is final, produce only one image to show them, using the same style text and subject; the confirmation image takes all lines, and each revision changes only the text. If they are not satisfied, change the text and regenerate this one image until they say it is fine; do not produce several at once for them to choose from, and do not change the reference image. If they approve, freeze it; if they point out what looks wrong or cannot say, ask them to point at one thing that is wrong, change one sentence of text, and regenerate. Rule out interference before judging: first equalise scene complexity and randomness, then judge whether the prompt is the problem.

**It can be skipped.** If the user says they do not need to see the image, are short of time, or trust you, confirm the text version and tell them they can flag anything that looks wrong later. In the same round, record "Art style: user confirmed without viewing an image" in the existing `## Production preferences` section of `AGENTS.md` (or the equivalent section in the project language); for a Chinese-language project, write that note in Chinese. If the section cannot be written, use the project working draft. Keep the note out of the style entity description because asset prompts reference the style entity.

## 9. Freezing

Once final, each line is a constant for the whole film. Save it as the Library style entity's description (section 10) and reference it from prompts as described in [asset image prompt structure](methods/formatRules/assets.md). Rewriting with synonyms makes constraints drift and is not worth gambling a whole film on. "The same block" guarantees nothing changes; it cannot guarantee the block itself is single-valued—two answers in one block still wobble at the whole-shot level. Single value comes from the single-value rule, not from freezing. Freezing guards drift; it does not promise 100% consistency. Use one language for the frozen style text; pasting both side by side means rewriting in every shot.

## 10. Landing it: save the style in the Library

Once final, save the style text in the global Library as a style entity under `entities/<style-id>.xml` with `kind="style"` (read [protocol/entity](../../protocol/entity/SKILL.md) before writing). The style entity is visible from every canvas and appears in a canvas reference rail whenever a generation node uses it; never store the style text in `AGENTS.md` or a canvas note.

- Put the final text in the default variant's `<desc>`: one axis per line with the axis name at the start, deleting axes this film does not use; do not write story, dialogue, storyboards, assets, explanations, or notes such as the confirmation date, the user's exact words, or "confirmed as text".
- Reference it in prompts with `@{<style-id>}` (or `@{<style-id>#desc}` for description text only). When an image type needs only a subset of axes, create a variant holding those selected lines (for example `id="sheet"` or `id="scene"`) and reference `@{<style-id>/<variant>}`; never paste the style text into prompts.
- The confirmation image is evidence, not the carrier. If the user keeps it, save an adopted image into the style entity's variant (Save to entity or Save as new variant); the app copies it into `media/imports/` and prompts referencing the entity then bind it as the style reference automatically when the model accepts one.
- What lands on disk is the text they saw and approved, unchanged. If you want to change one sentence before writing, show them the full revised text first and write only after they agree. After writing, read the entity description back and compare it character by character with the approved text; rewrite if a single character differs.
- For a film that generates no images at all, the style entity records the style of text cards, subtitles, and packaging (typeface, size, colour, position), and no confirmation image is produced.
- For a film mainly live action with generation only filling insert shots, write this text from the existing live-action footage (light, colour tone, grain, lens character), and at confirmation compare the generated image side by side with a live-action screenshot.
- Keep the rest of `AGENTS.md` (model, aspect ratio, production preferences, anything the user wrote) and record the style entity ID under `## Style`; change only the style entity when the style changes.
- The style entity is the film's single source: each asset image prompt references the style entity or its image-type variant instead of copying the text. Video prompts do not paste the style text; the visual style comes in through the already-fixed reference images and style entity reference. Only when one video has no reference images at all is the style reference added at the start.
- To change the style, change only the style entity and then redo what is affected; do not walk through dozens of prompts changing words one by one.
- Before writing to disk, check six things: is it the final version; are there leftover pointers (titles, director names, reference images, words like "Chinese-animation feel"); have storyboards or dialogue leaked in; are there negative sentences (beginning with "no", "without", "don't", "avoid", or "not"—rewrite them positively); are there ambiguous or unpicturable values ("seven or eight heads tall", "cinematic feel"); does it name this film's locations, props, or characters ("roller shutter door", "electric scooter", "cat hair")? The style entity says how to draw, not what to draw, so write materials in general terms such as "metal with rust and scratches"; weather (rain, snow), location types (street scene, street-front shop), and specific objects (cardboard box, phone screen, light box) belong in scenes and prompts, not the style entity.

In the same round, verify the saved text as described in [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work).
