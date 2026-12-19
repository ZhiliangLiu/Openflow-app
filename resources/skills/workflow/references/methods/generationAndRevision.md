# Generation and rework

For S5: set the budget and pass criteria before rolling; when a shot is wrong, decide which layer it belongs to, what to change first, and when to stop. This method owns budget, pass thresholds, the triage ladder, reroll discipline, model-prior workarounds, stop-loss, trigger-word logging, and rule solidification. For inspecting actual generated images or sampled video frames and diagnosing the failing visual dimension, use `visual-review` directly when that review is in scope; the pointer is conditional and never a recursive prerequisite.

Before every generation, ask the user what to generate, how many images or clips, and what it is meant to confirm. State that it will use compute; include an estimate only when reliable, otherwise say compute usage unknown. Follow the six-item plan and explicit authorization rule in `canvasAndDelivery` (`workflow` reference `references/methods/canvasAndDelivery.md`). An ordinary "continue", silence, a failed attempt, or a form failure is not new authorization for added quantity, a changed plan, or an extra retry.

## 1. Before rolling: budget and pass criteria

Write down "how many rolls, what counts as a pass" before rolling, and state both when asking authorization. Starting budgets: hero shots 4–8 rolls (if exceeded, change the wording); transitions and establishing shots 2–3; group scenes, multi-person dialogue, complex hands, mirrors and water 6–12 (split the shot first to reduce difficulty); low-resolution test rolls 2–4. Write the allocation before starting ("6 rolls: 3 with the same wording, 2 changing the light direction, 1 changing the camera position"); rolling a hero shot twice while rolling a transition eight times is the most common misallocation.

**Score Face, Light, Space, Action, and Performance from 1 to 5 by inspecting the actual result with `visual-review`**—never from prompt text, metadata, or a single still if motion or continuity is in question. A 5 holds up under full scrutiny (same person under extreme expression with eye micro-behavior; one motivated source, countable ratio and only allowed highlights; correct position/axis and landmark distances; weight transfer, contacts and cloth delay; continuous behavior, reaction before dialogue, one unexpected true choice); a 1 is the reject level (different person or dead eyes; flat/reversed light or no true black; crossed axis, teleporting and collapsed depth; floating/clipping; pushed expressions, dead face or cue-waiting). Any item at 1 means immediate rejection; face, light, or space below 3 rejects; a hero shot passes only with total ≥ 17 and performance ≥ 4; a transition passes with total ≥ 12 and face ≥ 3. After rolling, tick and rank; rolling 20 clips without finding one means criteria were not written down, not that quantity was insufficient. Judge a prompt by "how many hits out of 5", not "whether this one hit".

**No unauthorized retries.** A failed attempt does not authorize another roll. Before any rerun, additional sample, or retry outside the approved batch, check count, model, prompt, references, and specifications; any changed plan, added quantity, or retry beyond scope needs fresh explicit confirmation that it will use compute.

## 2. Triage: pin it to a layer first, then climb the ladder

Before changing anything, pin the symptom to one layer and check its usual cause first:

| What you see | Layer | Check first |
|---|---|---|
| Next shot has a different person or face | Identity | Only one identity reference attached? Appearance description competing with the reference image? Identity lock written? |
| Shot slides toward medium shot, compression absent, face deforms | Optics | One shot locks one viewpoint? Viewpoint, distance, and result written? Wrote "shoot the face with an ultra-wide angle"? |
| Image flat, face brightened, no true black | Light | Exposure priority, allowed highlights, contrast ratio, light direction written? |
| Action floats, props have no weight, looks like a game engine | Motion and physics | Contact points, weight transfer, in-transit states written? Total action beyond duration? |
| Space falls apart when camera moves, axis crossed, teleporting, prop duplicated | Space and scale | One unchanging spatial map per scene? Axis, landmark distances, object counts written? |
| Face acts while body rests, dead eyes, extras synchronized | Performance | Goals and tactics? Reaction before the line ends? Visible micro-event in each still stretch? |
| Dialogue, lip sync, timbre drift across shots | Dialogue and sound | Timbre block identical word for word? Non-speaking characters have still lips written? |
| Person or object from previous shot bleeds in, extra person appears | Context | Body contains "before, same as above, continue from the previous shot"? Only references in this shot attached? |
| The more you ban, the more it appears | Negative | Descriptive body contains "do not X"? Change to a positive state. |
| Rim light and studio light from sheet enter every shot | Boundary between sheet and shot | Sheet has rim or studio light? Sheet delivers only identity, structure, true color. |

For evidence-based visual inspection of actual frames and the failing dimension, use `visual-review`; for layer-specific fixes use the matching skill or workflow method conditionally (`motion-design` for contact, `performance-direction` for reactions, `shot-continuity` for an adjacent handover). Then climb the five steps, **one step per round**: (1) **change wording**—description, units, viewpoint, locks; cheapest, and after the first failure only this step is allowed; (2) **change reference or asset** only when the same place fails a second time, because rebuilding the sheet after one failure rebuilds a good sheet three times while the problem is in the prompt; (3) **change parameters**—number of clips, duration, viewpoint, temporarily turn off generated audio for singing shots; (4) **change content**—when action cannot finish within duration or a complex action is in the middle, go back to the storyboard: change transitional action into an already-arrived state, split two big actions; (5) **only work around** model priors (section 4).

Three rules: **patch only the failed part**, not the whole thing, because rewriting throws away what was right and makes the next version incomparable; **read back the reference material, not the previous prompt**, because when several versions in a row hit the wrong end the description has come loose from the material; **be able to say which layer is wrong before changing it**; if the text self-check passes but the result is still off, record generation bias, do not back-propagate into story changes, and do not promise that changing a few lines will definitely work.

## 3. Reroll with the same wording, or change

Can be rolled: slight composition offset, slightly off contrast ratio, hand height, action speed, random performance details—reroll the same wording. Cannot be rolled: identity drift, axis crossing or teleporting, floating or clipping, wrong lens character, reference composition inherited, text or watermark appearing, synchronized extras—change wording or reference. Gray zone: complex hands, multi-person dialogue, mirrors and water, crowded groups—split the shot first, then give it a small budget.

Four rules: **change one variable per round** (seed, one phrase, one reference, model switch); **for the first 2–3 attempts reroll the original wording** within the authorized batch to rule out randomness first; **stop after three misses with the same wording**, then change wording, reference, or split the shot and recount three—do not roll the same line up to the ninth time; **archive hits** and state what they anchor (face, light, geometry, or composition).

A selection at low resolution is not a final shot: record the parameters → rerun at a higher setting with the same wording → score the face again. If the face collapses or skin turns waxy after upscaling, this line only holds at low resolution. Each reroll or change in plan still requires checking the authorized batch; no retry is automatic.

## 4. What cannot be fixed: model priors

If two versions in a row have the same symptom, rule on it here first. If it hits, change the structure; do not add more description.

| What you see | Cause | What to do |
|---|---|---|
| Flat light, brightened face | Fill-light prior | Semi-fixable: hard-code backlit exposure and allow deep shadow; if still flat, switch to a side-backlight composition or a night scene |
| The more you ban, the more it appears | Negation injects the concept into the image | Fixable: change to positive sentences and bracket them on both sides |
| More than 15 people collapse to 3–5 | Crowds are treated as countable individuals | Work around: treat the crowd as an asset plus a few foreground extras; write bodies at the edges, not a headcount |
| Writing "ultra-wide" deforms the face | Takes the widest stereotype | Work around: write degrees plus distance |
| Compound camera moves get averaged | Two camera moves in one shot | Work around: keep only one main axis |
| Mouth off sync, refuses to sing | Capability gap | Work around: record the track first, turn off generated audio, lock lip sync, lay the track in post |
| Adjectives have no binding force | Decorative words expand the sampling space | Fixable: replace with checkable facts |
| Final clip only one or two seconds | Duration mechanism | Work around: rearrange the clip count into an even split |
| Equipment words are almost ineffective | Video models do not understand equipment | Work around: write results for video; keep equipment words for images only |

For anything ruled "work around", write the workaround into the project status file and use it directly in the next version.

## 5. Stop-loss: see whether failures share a shape

Every time it fails in the same place (same shape) → change only that line of wording, not the structure. Every time it fails differently (different shapes) → simplify the shot, not the sentence: split it in two, remove one action, change the angle. If one shot has gone through a dozen versions without passing, change the shot, not the sentence; it is beyond the model's capability boundary and continuing is sunk cost. After crossing the stop-loss line, do not submit the original wording again; deleting adjectives alone is useless—the shot itself cannot contain it, and deleting words will not save it.

## 6. Attribute a failure to one word first

When reworking, ask first: can this failure be attributed to **one word**? If yes, record it in the project's trigger-word ledger, and clean by word family, not by individual word:

| Trigger word (word family) | What the model actually did | Change to |
|---|---|---|
| soft, gentle, softly | soft light, soft focus, soft shadows | low, light, small, faint |

Recording only a phenomenon such as "the eyes look fake" cannot be searched next time, and the mistake repeats; recording only a single word and not the word family will miss related forms such as "softly" when the log says "soft". The full easily-mis-triggered word table lives in `promptWriting` (`workflow` reference `references/methods/promptWriting.md`).

## 7. Solidify judgment into rules

The rule library is a scar log, not an aesthetic manifesto: only judgments of the form "a shot was wasted because this was not written" deserve to be codified. Three questions before writing: will it recur across shots (record one-off cases only in the log); can it be tied to a specific block or slot (if you cannot answer "where to change it", do not write it); does it hold only for this film (write it into the production notes document under `docs/` in the Library; only across films may you propose improving this skill's methodology). Entries are always three-part: **symptom → fix → which block to put it in**. Append new entries; do not reorder or delete old entries. Writing a rule does not mean it is followed: periodically review a few passed prompts, patch rules that were not executed, and do not treat "written into the document" as "in effect".
