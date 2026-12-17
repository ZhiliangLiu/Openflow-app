# Determining the style

**Style is not a word; it is a set of values on a group of axes.** Determining the style has exactly one job: turn what the user gives you into a point, write it as one fixed set of axis lines, and freeze it.

Every rule below follows from that sentence; they are not a list of patches.

## 1. Model: style is an axis space

Every picture has a position on these fourteen axes:

Medium and craft / Period feel / Shape and line / Realism / Palette / Light and shadow / Material and texture / Body proportions / Space and composition / Information density / Camera language / Tone / Finish / Boundary

The stored text writes one axis per line, and an asset image prompt takes only the lines its type needs ([asset image prompt structure](methods/formatRules/assets.md)).

The **boundary** axis governs "which side it most easily drifts to", but it must be written positively: state what that side should look like, and do not write "no X". This line is copied verbatim into the asset image prompts that take style lines, and "no 3D" or "not vivid" would bring 3D and vividness into the reference images, which then carry into every video through those references.

The **camera language** axis records only the film's viewing-angle and shot-size habits (mostly eye level, many close shots, camera at human eye height); it does not record in-shot movement: push, pull, pan and track are set in each prompt and must also obey the chosen model's rules.

**A specific film is one point in this space.** A style word is a large region of the space. A sentence like "make it look premium" is a region with an unclear direction.

Anything the user gives — a word, a title, an image, an adjective, a sentence like "that kind of feeling" — **is only a pointer, not a value.**

So the task is fixed: **follow the pointer, narrow the region down to a point, then write that point as text.**

This step needs no separate rules for "the user gave an image" or "the user gave a director's name". Pointers differ in precision; they are read the same way.

## 2. Three invariants

**Single-value rule.** Each axis may land on only one value. Two values mean it is not settled. An approximate number is also two values: "seven or eight heads tall" must land as "7 heads tall".

**Observability rule.** Every value must be verifiable in the picture — you must be able to say what it looks like. If you cannot, it has not landed. "Cinematic restraint", "looks comfortable" and "Chinese-animation feel" all fail to say what something looks like; replace them with where the light comes from, how many colours are in the palette and how faces are drawn.

**Remove-the-pointer rule.** The final text must still hold after the original pointer is removed. If it falls apart when removed, the text described the pointer, not a value.

The three invariants govern everything that follows. When you meet an unfamiliar input, running it through these three is faster than working through a checklist.

## 3. The four translation steps

**1. Read.** Follow the pointer and read off as many of the fourteen axes as you can. The more concrete the pointer, the more you can read: an image yields more than a title, a title more than a word, and an adjective yields almost nothing.

**2. Fill the gaps.** For an axis you cannot read, either fill in the most conservative executable value by professional judgement, or ask (the criterion for asking is in the next section).

**3. Converge.** Combine the live pointer, the values you read and the values you filled into one point. After combining, read it back once: can these fourteen values hold at the same time?

**4. Remove the pointer.** Delete the word, title, image and director's name from the text entirely, then read it again. If it still holds, the translation is complete.

Reading copies, filling judges, converging combines, removing the pointer accepts. Miss any one of the four steps and what comes out is an average or a hash.

## 4. What to ask

**Ask only one kind of question: about an axis you cannot read where a wrong answer would make it a different film.**

There is only one test: **if this axis is answered wrongly, is it "another film" or "another detail"?**

- Another film → ask
- Only a difference in detail → decide yourself

So "who is it for" must be asked — a film for children and one for clients are two different films. "Is the third palette colour ochre or brick red" need not be asked — that is detail.

This test does not depend on the names of the axes. If axes are added or replaced later, the test does not need to change.

**Realistic or non-realistic will almost always make it another film.** If the user has not said, offer two versions on this axis (one realistic, one non-realistic) instead of guessing for them before the style is set.

For the rhythm of asking and its exceptions (by default one at a time, three cases where three items may be listed at once, and settling on a value after asking the same thing twice) see `references/responseStyle.md`.

**If the same axis has been asked twice and the answer is still "whatever": for an axis that is only detail, land on the most conservative feasible value, explain the reason and tell them they can overrule it; for an axis that would make it another film, write two different text versions, describe in one sentence each what it looks like, let them pick one, and only then produce the one confirmation image.** Do not ask a third time: a third round of questioning is not gathering information, it is making things hard for them.

## 5. Two failures, two cures

A style can fail in only two ways:

**Wobble.** The same block of text run several times gives different results. This is a stability failure.

**Wrong.** Several runs all come out the same, but it is not what the user wants. This is a fidelity failure.

Check both; checking only one will always miss something.

**Wobble also has only two causes:**

- An axis is still empty → **fill the value**
- An axis landed on two values → **delete one**

How do you tell them apart? **Look at the size of the change.** Detail changing (hue slightly off, more or less grain) is a missing item; the paradigm changing (this one realistic, that one cartoon) is a conflict.

The prescription for conflict is subtraction. Filling only makes both values harder and the wobble worse.

## 6. Conflict and fusion are the same thing

Because style is an axis space:

**Conflict** = two values on the same axis. The default handling is to pick one; if you cannot, move on to the three split strategies below.

**Fusion** = take values on different axes separately, then set the main axis and the proportions. It is not "splicing" two styles together but **assigning a source to each axis**.

Neither needs a special methodology; both are direct consequences of the axis-space model.

**Fusion must state proportions.** With the same set of axes, neon at half and neon only on the sign are two different films. Write proportions as observable sentences, not weight symbols.

**Write the per-axis assignment down.** Record which axis comes from which source in the same file and version it together with the style text. Left unwritten, the next shot relies on memory, and memory drifts.

**When irreconcilable, split.** Three routes, from cheapest to most expensive:

- Partition: separate sections by time (section A / section B) or by element (characters / environment)
- Layer: one main style section, with an exception section pasted onto specified shot numbers; the exception section never mixes into the main section
- Two versions: when the difference is too large, produce two versions for the user to choose and do not force a third hybrid

## 7. What it looks like when written

Once "Disney" is translated, it comes out roughly like the paragraph below. The example shows the values; the stored text prefixes each line with its axis name (section 10) so an image type can select its lines. Every item lands on a value, with no pointer and no negative sentence (tone, period feel, realism and information density are omitted from this example; add them per film in actual delivery):

Write the final text in the project content language. Use plain, observable descriptions without model names, platform names, or source titles. Keep style terms in that language and do not mix prose from another language; for a Chinese-language project, write the style text in Chinese. Keep any required model syntax in model prompts as specified by the selected format. The English sample below is an equivalent example; render it in the project content language when delivering.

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

The text never mentions Disney and contains no words like "classic" or "premium" — it passes the remove-the-pointer rule. What were originally meant to be "no 3D, no low saturation" became "always flat two-dimensional drawing" and "colours saturated and bright".

This text corresponds only to the hand-drawn route. For 3D, replace the whole text rather than changing a few words.

## 8. Verification

Before each style image or rerun, follow [generation authorization](methods/canvasAndDelivery.md#3-keep-confirmation-authorization-and-adoption-separate). For a text-only confirmation, skip generating the image.

**Stability (optional).** Run the same block of text two or three times and see whether it is the same point; if unstable, go back and change the text instead of rolling more times and hoping.

**One image for confirmation.** After the text is final, produce only one image to show them. If they are not satisfied, change the text and regenerate this one image until they say it is fine; do not produce several at once for them to choose from, and do not change the reference image.

**How to produce it.** The same style text and the same subject, one image; the confirmation image takes all lines. Each revision changes only the text, not the image.

**They look at the image.** If they approve, freeze it; if they point out what does not look right, **change the text and regenerate this image, do not change the image**; if they cannot say, ask them to point at one thing that is wrong, then change one sentence.

**It can be skipped.** If the user says they do not need to see the image, are short of time, or trust you, confirm the text version and tell them they can flag anything that looks wrong later. In the same round, record "Art style: user confirmed without viewing an image" in the existing `## Production preferences` section of AGENTS.md (or the equivalent section in the project language). When the project content language is Chinese, write that note in Chinese. If the section cannot be written, use the project working draft. Keep the note out of the style entity description because asset prompts reference the style entity.

**Rule out interference before judging.** First equalise scene complexity and randomness, then judge whether the prompt is the problem.

## 9. Freezing

Once final, each line is a constant for the whole film. Save it as the Library style entity's description (section 10) and reference it from prompts as described in [asset image prompt structure](methods/formatRules/assets.md).

Rewriting with synonyms makes constraints drift, and it is not worth gambling a whole film on it.

**"The same block" guarantees that nothing changes; it cannot guarantee that the block itself is single-valued.**
Two answers inside one block still wobble when you paste the same block, and it wobbles at the whole-shot level. Single value is guaranteed by the single-value rule, not by freezing.

Use one language for the frozen style text. Pasting both side by side means rewriting in every shot.

## 10. Landing it: save the style in the Library

Once final, save the style text in the global Library as a style entity under `entities/<style-id>.xml` with `kind="style"` (read [protocol/entity](../../protocol/entity/SKILL.md) before writing). The style entity is visible from every canvas and appears in a canvas reference rail whenever a generation node uses it; never store the style text in AGENTS.md or in a canvas note.

- Put the final text in the default variant's `<desc>`: one axis per line with the axis name at the start, deleting axes this film does not use; do not write story, dialogue, storyboards or assets, or explanations, nor notes such as the confirmation date, the user's exact words or "confirmed as text".
- Reference it in prompts with `@{<style-id>}` (or `@{<style-id>#desc}` for description text only). When an image type needs only a subset of axes, create a variant holding those selected lines (for example `id="sheet"` or `id="scene"`) and reference `@{<style-id>/<variant>}`; never paste the style text into prompts.
- The confirmation image is evidence, not the carrier. If the user keeps it, save an adopted image into the style entity's variant (Save to entity or Save as new variant); the app copies it into `media/imports/` and prompts referencing the entity then bind it as the style reference automatically when the model accepts one.
- What lands on disk is the text they saw and approved, unchanged. If you want to change one sentence before writing, show them the full revised text first and write only after they agree. After writing, read the entity description back and compare it character by character with the approved text; rewrite if a single character differs.
- For a film that generates no images at all, the style entity records the style of text cards, subtitles and packaging (typeface, size, colour, position), and no confirmation image is produced.
- For a film that is mainly live action with generation only filling insert shots, write this text from the existing live-action footage (light, colour tone, grain, lens character), and at confirmation compare the generated image side by side with a live-action screenshot.
- Keep the rest of AGENTS.md (model, aspect ratio, production preferences and anything the user wrote) and record the style entity ID under `## Style`; change only the style entity when the style changes.
- It is the film's single source: each asset image prompt references the style entity or its image-type variant instead of copying the text. Video prompts do not paste the style text; the visual style comes in through the already fixed reference images and style entity reference. Only when one video has no reference images at all is the style reference added at the start.
- To change the style, change only the style entity and then redo what is affected; do not go through dozens of prompts changing words one by one.
- Before writing to disk, check six things: is it the final version; are there leftover pointers (titles, director names, reference images, words like "Chinese-animation feel"); have storyboards or dialogue leaked in; are there negative sentences (those beginning with "no", "without", "don't", "avoid" or "not" — rewrite them positively); are there ambiguous values or words that cannot be pictured ("seven or eight heads tall", "cinematic feel"); does it name this film's locations, props or characters ("roller shutter door", "electric scooter", "cat hair") — the style entity says how to draw, not what to draw, so write materials in general terms such as "metal with rust and scratches"; weather (rain, snow), location types (street scene, street-front shop) and specific objects (cardboard box, phone screen, light box) also count as "what to draw" and belong in scenes and prompts, not in the style entity.

In the same round, verify the saved text as described in [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work).

## 11. What not to do

- Do not write the pointer into the prompt as-is (word, title, director's name, platform name, file name)
- Do not let one axis land on two values
- Do not write negative sentences in the style text (each selected line is pasted verbatim into the asset image prompts that need it)
- Do not write in-shot movement in the style section (push, pull, pan and track are set in each prompt)
- Do not fix conflict by filling values
- Do not replace the text block with an image (images are evidence and acceptance, not the carrier)
- Do not use "the same block" in place of "single value"
- Do not run two languages side by side
- Do not rely on rolling several times and hoping
- Do not scatter the style into each storyboard card or canvas note (keep one style entity in the Library and reference it from prompts)
- Do not paste the style text into an asset prompt; reference the style entity or its image-type variant ([asset image prompt structure](methods/formatRules/assets.md))
- Follow the language rule in section 7. MiniMax H3 key names, tags, and vocabulary lists are model syntax.
- Do not promise 100% consistency
