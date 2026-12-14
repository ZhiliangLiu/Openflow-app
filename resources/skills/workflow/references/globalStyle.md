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

**Single-value rule.** Each axis may land on only one value. Two values mean it is not settled. An approximate number is also two values: "seven or eight heads tall" (七八头身) must land as "7 heads tall".

**Observability rule.** Every value must be verifiable in the picture — you must be able to say what it looks like. If you cannot, it has not landed. "Cinematic restraint" (电影的分寸), "looks comfortable" (看着舒服) and "Chinese-animation feel" (国漫感) all fail to say what something looks like; replace them with where the light comes from, how many colours are in the palette and how faces are drawn.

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

Write the final text in the user's language. Use plain, observable descriptions without model names, platform names, or source titles. For Chinese output, express style terms in Chinese and avoid mixing in English prose. Keep any required model syntax in model prompts as specified by the selected format.

```
经典二维手绘动画，赛璐璐上色。闭合的黑色描边，粗细均匀，转角圆润，线条连续。
单主光从左后上方 45 度来；阴影柔和的渐变，最暗处停在中灰，边缘带暖色轮廓光。
色板：暖琥珀与奶油色作底（约占画面 70%），青绿色作点缀，控制在 5% 以内；肤色浅而均匀。
角色：眼睛约占脸的三分之一，每只虹膜两个高光，鼻子小而圆，四肢线条平顺简化，
表情幅度约为真人的两倍；动物拟人、直立、手为人的手。身体 6.5 头身。
背景用柔和的水彩画法，两个景深层次（前景清晰、远景朦胧），舞台式的平面调度。
镜头：平视、正面，机位与人眼齐平，中景和近景为主。
完成度：干净，线条单一清晰，色块平整，边缘整齐。
边界：始终是平面的二维绘制；皮肤是平涂色块；色彩饱和而明亮；脸部五官简化、卡通比例；
笔触平滑；明暗反差温和，暗部透亮。
```

The text contains none of the characters 迪士尼 (Disney) and no words like "classic" or "premium" — it passes the remove-the-pointer rule. What were originally meant to be "no 3D, no low saturation" became "always flat two-dimensional drawing" and "colours saturated and bright".

This text corresponds only to the hand-drawn route. For 3D, replace the whole text rather than changing a few words.

## 8. Verification

Before each style image or rerun, follow [generation authorization](methods/canvasAndDelivery.md#3-keep-confirmation-authorization-and-adoption-separate). For a text-only confirmation, skip generating the image.

**Stability (optional).** Run the same block of text two or three times and see whether it is the same point; if unstable, go back and change the text instead of rolling more times and hoping.

**One image for confirmation.** After the text is final, produce only one image to show them. If they are not satisfied, change the text and regenerate this one image until they say it is fine; do not produce several at once for them to choose from, and do not change the reference image.

**How to produce it.** The same style text and the same subject, one image; the confirmation image takes all lines. Each revision changes only the text, not the image.

**They look at the image.** If they approve, freeze it; if they point out what does not look right, **change the text and regenerate this image, do not change the image**; if they cannot say, ask them to point at one thing that is wrong, then change one sentence.

**It can be skipped.** If the user says they do not need to see the image, are short of time, or trust you, confirm the text version and tell them they can flag anything that looks wrong later. In the same round, record "Art style: user confirmed without viewing an image" in the existing `## Production preferences` or `## 生产偏好` section of AGENTS.md. For Chinese output, use "画风：用户未看图确认". If the section cannot be written, use the project working draft. Keep the note out of the style text because asset prompts copy the style lines verbatim.

**Rule out interference before judging.** First equalise scene complexity and randomness, then judge whether the prompt is the problem.

## 9. Freezing

Once final, each line is a constant for the whole film. Copy the selected lines into prompts as described in [asset image prompt structure](methods/formatRules/assets.md).

Rewriting with synonyms makes constraints drift, and it is not worth gambling a whole film on it.

**"The same block" guarantees that nothing changes; it cannot guarantee that the block itself is single-valued.**
Two answers inside one block still wobble when you paste the same block, and it wobbles at the whole-shot level. Single value is guaranteed by the single-value rule, not by freezing.

Use one language for the frozen style text. Pasting both side by side means rewriting in every shot.

## 10. Landing it: write into the project directory's AGENTS.md

Once final, the style text is written permanently into **the project directory's AGENTS.md** (at the same level as the canvas), not scattered through prompts or storyboard cards.

- Use the existing style section, `## Art style` or `## 画风`. In a new project use the heading in [preferences](preferences.md). Put only the final text in its body, one axis per line with the axis name at the start, and delete axes this film does not use; do not write story, dialogue, storyboards or assets, or explanations, nor notes such as the confirmation date, the user's exact words or "confirmed as text" (文字确认).
- The style section stores text only: the confirmation image is not written into AGENTS.md, not attached to the canvas, not used as a reference image and not added to the asset library.
- What lands on disk is the text they saw and approved, unchanged. If you want to change one sentence before writing, show them the full revised text first and write only after they agree. After writing, read the section back and compare it character by character with the approved text; rewrite if a single character differs.
- For a film that generates no images at all, this section records the style of text cards, subtitles and packaging (typeface, size, colour, position), and no confirmation image is produced.
- For a film that is mainly live action with generation only filling insert shots, write this text from the existing live-action footage (light, colour tone, grain, lens character), and at confirmation compare the generated image side by side with a live-action screenshot.
- Keep the rest of AGENTS.md (model, aspect ratio, production preferences and anything the user wrote); change only the style section.
- It is the film's single source: each asset image prompt copies the lines its type needs from this section, verbatim, without a separate copy or rewrite. Video prompts do not paste the style text; the visual style comes in through the already fixed reference images. Only when one video has no reference images at all is the style text pasted at the start.
- To change the style, change only this section and then redo what is affected; do not go through dozens of prompts changing words one by one.
- Before writing to disk, check six things: is it the final version; are there leftover pointers (titles, director names, reference images, words like "Chinese-animation feel"); have storyboards or dialogue leaked in; are there negative sentences (those beginning with 不, 无, 别, 避免, 不要 — "no", "without", "don't", "avoid", "not" — rewrite them positively); are there ambiguous values or words that cannot be pictured ("seven or eight heads tall", "cinematic feel"); does it name this film's locations, props or characters ("roller shutter door", "electric scooter", "cat hair") — the style section says how to draw, not what to draw, so write materials in general terms such as "metal with rust and scratches"; weather (rain, snow), location types (street scene, street-front shop) and specific objects (cardboard box, phone screen, light box) also count as "what to draw" and belong in scenes and prompts, not in the style section.

In the same round, create an art style note node on the current canvas with `addCanvasNode` and put the style text in its `data.text`; verify the saved text as described in [saving finalized work](methods/canvasAndDelivery.md#6-saving-finalized-work). The `AGENTS.md` section stays the source of truth, so update the note from it when the text changes. If note creation is unavailable, tell the user once that the art style is stored in AGENTS.md for now.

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
- Do not scatter the style into each storyboard card (store a single copy in `AGENTS.md`, mount it as a canvas note, and copy from there when producing asset images)
- Do not paste the whole style block into an asset prompt by default; select the lines by image type ([asset image prompt structure](methods/formatRules/assets.md))
- Follow the language rule in section 7. MiniMax H3 key names, tags, and vocabulary lists are model syntax.
- Do not promise 100% consistency
