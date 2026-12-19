# Generation and rework

For S5: set the budget and pass criteria before rolling; when a shot is wrong, decide which layer it belongs to, what to change first, and when to stop. This method owns budget, pass thresholds, the triage ladder, reroll discipline, model-prior workarounds, stop-loss, trigger-word logging, and rule solidification. For inspecting actual generated images or sampled video frames and diagnosing the failing visual dimension, use the `visual-review` skill directly when that review is in scope; the pointer is conditional and never a recursive prerequisite.

Before every generation, ask the user: what to generate, how many images or clips, and what it is meant to confirm. State that it will use compute; include an estimate only when reliable, otherwise say compute usage unknown. Follow the six-item plan and explicit authorization rule in `canvasAndDelivery` (`workflow` reference `references/methods/canvasAndDelivery.md`). An ordinary "continue", silence, a failed attempt, or a form failure is not new authorization for added quantity, a changed plan, or an extra retry.

## 1. Before rolling: budget and pass criteria

Write down "how many rolls, what counts as a pass" before rolling, instead of deciding halfway by mood. When asking the user for authorization, state both together.

| Shot | Budget |
|---|---|
| Hero shot | 4–8 rolls; if exceeded, change the wording |
| Transition, establishing | 2–3 rolls |
| Group scenes, multi-person dialogue, complex hands, mirrors and water | 6–12 rolls; split the shot first to reduce difficulty |
| Low-resolution test rolls | 2–4 rolls |

Write the allocation of uses before starting: "this shot has a budget of 6 rolls: 3 with the same wording, 2 changing the light direction, 1 changing the camera position". Rolling a hero shot only twice while rolling a transition 8 times is the most common budget misallocation.

**Score each of five items from 1 to 5 by inspecting the actual result with the `visual-review` skill** — never from prompt text, metadata, or a single still if motion or continuity is in question:

| Item | 1 point (reject immediately) | 5 points (what a hero shot wants) |
|---|---|---|
| Face | Different person, drifting features, dead eyes | Still the same person under extreme expression, with micro-behavior in the eyes |
| Light | Flat light, face brightened by fill, no true black, reversed light direction | Single motivated source, countable contrast ratio, highlights only where allowed |
| Space | Crossing the axis, teleporting, drifting furniture, collapsed depth | Camera position and axis all correct, landmark distances match the reference |
| Action | Floating, clipping, formless | Weight transfer, contact points, cloth delay all present |
| Performance | Pushed expressions, waiting for cues, dead face | Continuous behavior, reaction before dialogue, one unexpected but real choice |

Reject and pass: any item at 1 means immediate rejection; if face, light, or space is below 3, reject; a hero shot passes only with a total ≥ 17 and performance ≥ 4; a transition passes with a total ≥ 12 and face ≥ 3. After rolling, just tick and rank; no more discussion. Rolling 20 clips and not finding one means the criteria were not written down, not that the quantity is insufficient. To judge whether a prompt is well written, look at "how many hits out of 5", not "whether this one hit".

**No unauthorized retries.** A failed attempt does not authorize another roll. Before any rerun, additional sample, or retry outside the user's approved batch, check the count, model, prompt, references, and specifications; any changed plan, added quantity, or retry beyond scope needs fresh explicit confirmation that it will use compute.

## 2. Triage: pin it to a layer first, then climb the ladder

Before changing anything, pin the symptom to one layer and check its usual cause first:

| What you see | Layer | Check first |
|---|---|---|
| The next shot has a different person or a different face | Identity | Is only one identity reference attached? Does the appearance description compete with the reference image? Is an identity lock written? |
| The shot slides toward a medium shot, what should be compressed is not compressed, the face deforms | Optics | Does one shot lock one viewpoint? Are viewpoint, distance, and result written? Did you write "shoot the face with an ultra-wide angle"? |
| The image is flat, the face is brightened, there is no true black | Light | Exposure priority, allowed highlights, contrast ratio, light direction written? |
| Action floats, props have no weight, it looks like a game engine | Motion and physics | Contact points, weight transfer, in-transit states written? Is the total amount of action beyond the duration? |
| Space falls apart when the camera moves, axis crossed, teleporting, prop duplicated | Space and scale | Does each scene have one unchanging spatial map? Are the axis, landmark distances, and object counts written? |
| The face acts while the body rests, dead eyes, extras synchronized | Performance | Are there goals and tactics? Is the reaction earlier than the end of the line? Is there a visible micro-event in each otherwise still stretch? |
| Dialogue, lip sync, timbre drift across shots | Dialogue and sound | Is the timbre block identical word for word? Do non-speaking characters have still lips written? |
| A person or object from the previous shot bleeds into this shot, an extra person appears | Context | Does the body contain "before, same as above, continue from the previous shot"? Are only references appearing in this shot attached? |
| The more you ban, the more it appears | Negative | Does the descriptive body contain "do not X"? Change it to a positive state. |
| Rim light and studio light from the sheet enter every shot | Boundary between sheet and shot | Does the sheet have rim light or studio light? The sheet only delivers identity, structure, and true color. |

For evidence-based visual inspection of actual frames and the failing dimension, use the `visual-review` skill; for the layer's detailed fix guidance, use the matching skill or workflow method conditionally (for example the `motion-design` skill for contact, the `performance-direction` skill for reactions, the `shot-continuity` skill for an adjacent handover).

Then climb the five steps, **one step per round**:

1. **Change wording**: description, units, viewpoint, locks. Cheapest; after the first failure, only this step is allowed.
2. **Change reference or asset**: only when the same place fails a second time may you touch the asset. Rebuilding the sheet after a single failure will rebuild a good sheet three times while the problem is still in the prompt.
3. **Change parameters**: number of clips, duration, viewpoint, temporarily turn off generated audio for singing shots.
4. **Change content**: action cannot finish within the duration, or a complex action is placed in the middle; go back to the storyboard: change transitional action into an already-arrived state, split two big actions in one shot.
5. **Only work around**: model priors, see section 4.

Three rules: **patch only the failed part**, do not rewrite the whole thing — that throws away what was right and makes the next version incomparable. **Read back the reference material, not the previous prompt** — when several versions in a row hit the wrong end, usually the description has come loose from the material. **Be able to say which layer is wrong before changing it**; if the text self-check passes but the result is still off, record it as generation bias, do not back-propagate into story changes, and do not promise that changing a few lines will definitely work.

## 3. Reroll with the same wording, or change

| Category | Examples | Handling |
|---|---|---|
| Can be rolled | Slight composition offset, slightly off contrast ratio, hand height, action speed, random performance details | Reroll with the same wording |
| Cannot be rolled | Identity drift, axis crossing or teleporting, floating or clipping, wrong lens character, reference composition inherited, text or watermark appearing, synchronized extras | Change wording or change reference |
| Gray zone | Complex hands, multi-person dialogue, mirrors and water, crowded groups | Split the shot first to reduce difficulty, then give it a small budget |

Four rules:

1. **Change one variable per round**: seed, one phrase, one reference, model switch; change only one at a time.
2. **For the first 2–3 attempts, reroll with the original wording** within the authorized batch; rule out randomness first, then talk about changing wording.
3. **Stop after three misses with the same wording**; change wording, change reference, or split the shot, then recount three. Do not roll the same line up to the ninth time.
4. **Archive hits**, and state what they anchor: face, light, geometry, or composition.

A selection at low resolution is not a final shot: record the parameters -> rerun at a higher setting with the same wording -> score the face again. If the face collapses or the skin turns waxy after upscaling, this line only holds at low resolution. Each reroll or change in plan still requires checking the authorized batch; no retry is automatic.

## 4. What cannot be fixed: model priors

If two versions in a row have the same symptom, rule on it in this table first. If it hits, change the structure; do not add more description.

| What you see | Cause | What to do |
|---|---|---|
| Flat light, brightened face | Fill-light prior | Semi-fixable: hard-code backlit exposure and allow the face to fall into deep shadow; if still flat, switch to a side-backlight composition or a night scene |
| The more you ban, the more it appears | Negation injects the concept into the image | Fixable: change to positive sentences and bracket them on both sides |
| More than 15 people collapse to 3–5 | Crowds are treated as countable individuals | Work around: treat the crowd as an asset plus a few foreground extras; write bodies at the edges, not a headcount |
| Writing "ultra-wide" deforms the face as soon as you shoot it | Takes the widest stereotype | Work around: write degrees plus distance |
| Compound camera moves get averaged | Two camera moves in one shot | Work around: keep only one main axis |
| Mouth off sync, refuses to sing | Capability gap | Work around: record the track first, turn off generated audio, lock lip sync, lay the track in post |
| Adjectives have no binding force | Decorative words expand the sampling space | Fixable: replace with checkable facts |
| The final clip is only one or two seconds | Duration mechanism | Work around: rearrange the clip count into an even split |
| Equipment words are almost ineffective | Video models do not understand equipment | Work around: write results for video; keep equipment words for images only |

For anything ruled "work around", write the workaround into the project status file and use it directly in the next version.

## 5. Stop-loss: see whether failures share a shape

- **Every time it fails in the same place (same shape)** -> change only that line of wording, not the structure.
- **Every time it fails differently (different shapes)** -> simplify the shot, not the sentence: split it in two, remove one action, change the angle.
- If one shot has gone through a dozen versions without passing, change the shot, not the sentence. At that point it is beyond the model's capability boundary, and continuing is sunk cost.
- After crossing the stop-loss line, do not submit the original wording again. Deleting adjectives alone is useless — the shot itself cannot contain it, and deleting words will not save it.

> Example: the door simply will not break open, and the actor dawdles at the door and freezes. The fix is to put "already in the middle of breaking down the door" at the start of the clip, and cover the approach in a separate shot.

## 6. Attribute a failure to one word first

When reworking, ask first: can this failure be attributed to **one word**? If yes, record it in the project's trigger-word ledger, and clean by word family, not by individual word:

| Trigger word (word family) | What the model actually did | Change to |
|---|---|---|
| soft, gentle, softly | soft light, soft focus, soft shadows | low, light, small, faint |

Recording only a phenomenon such as "the eyes look fake" cannot be searched next time, and the mistake repeats; recording only a single word and not the word family will miss related forms such as "softly" when the log says "soft". The full easily-mis-triggered word table lives in the workflow method `promptWriting` (`workflow` reference `references/methods/promptWriting.md`).

## 7. Solidify judgment into rules

The rule library is a scar log, not an aesthetic manifesto: only judgments of the form "a shot was wasted because this was not written" deserve to be codified. Before writing, pass three questions:

1. Will it recur across shots? Record one-off cases only in the log.
2. Can it be tied to a specific block or slot? If you cannot answer "where to change it", do not write it.
3. Does it hold only for this film? If yes, write it into the production notes document under `docs/` in the Library; only if it holds across films may you propose improving this skill's methodology.

Entries are always three-part: **symptom -> fix -> which block to put it in**. Append new entries for new pitfalls; do not reorder or delete old entries. Writing a rule does not mean it is followed: periodically review a few passed prompts, patch rules that were not executed, and do not treat "written into the document" as "in effect".
