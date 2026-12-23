# Generation and rework

For S5: set the budget and pass criteria before rolling; when a shot is wrong, decide which layer it belongs to, what to change first, and when to stop. This method owns budget, pass thresholds, the triage ladder, reroll discipline, current model-prior workarounds, stop-loss, trigger-word logging, and rule solidification. Use skill `visual-review` directly for inspecting actual generated images or frames and diagnosing the failing dimension; the pointer is conditional.

Before every generation or retry, follow the six-item plan and explicit compute authorization rule in `references/methods/canvasAndDelivery.md` section 3, including the plain-language compute statement. Any rerun, added sample, or retry outside the approved batch requires fresh authorization under that rule.

## 1. Before rolling: budget and pass criteria

Write down "how many rolls, what counts as a pass" before rolling, and state both when asking authorization. Starting budgets: hero shots 4–8 rolls (if exceeded, change wording); transitions and establishing shots 2–3; group scenes, multi-person dialogue, complex hands, mirrors, and water 6–12 (split the shot first); low-resolution test rolls 2–4. Write the allocation before starting ("6 rolls: 3 with the same wording, 2 changing light direction, 1 changing camera position"); rolling a hero twice while rolling a transition eight times is the most common misallocation.

**Pass/fail criteria**: inspect actual results with skill `visual-review`—never from prompt text, metadata, or a single still if motion or continuity is in question. A shot passes only when no defect is visible: same person, face, and identity under extreme expression; one motivated light source with a countable ratio and only allowed highlights; correct position, axis, and landmark distances; weight transfer, contacts, and cloth delay; continuous behavior, reaction before dialogue, one true choice rather than cue-waiting. Any visible defect rejects the shot: different person or dead eyes; flat or reversed light or no true black; crossed axis, teleporting, or collapsed depth; floating or clipping; pushed expression, dead face, or cue-waiting. Record hero versus transition criteria before rolling; reject any failure and rework under section 2. Tick and rank against criteria after rolling; 20 clips without a hit means criteria were not written down, not that quantity was insufficient. Judge a prompt by hit rate against criteria, not one lucky roll.

A failed attempt does not authorize another roll; see `references/methods/canvasAndDelivery.md` section 3.

## 2. Triage: pin it to a layer first, then climb the ladder

Before changing anything, pin the symptom to one layer and check its usual cause first:

| What you see | Layer | Check first |
|---|---|---|
| Next shot has a different person or face | Identity | Only one identity reference attached? Appearance description competing with it? Identity lock written? |
| Shot slides toward medium shot, compression absent, face deforms | Optics | One shot locks one viewpoint? Viewpoint, distance, and result written? Wrote "ultra-wide" for the face? |
| Image flat, face brightened, no true black | Light | Exposure priority, allowed highlights, contrast ratio, light direction written? |
| Action floats, props have no weight, looks like a game engine | Motion and physics | Contact points, weight transfer, in-transit states written? Total action beyond duration? |
| Two people touch the wrong way, turn round, or let go at the end | Contact and ending | Front and behind, facing, arm path, and held last second written? If they were, fix the pose with a still first (skill `video-prompting`) |
| The picture jumps between two clips although the poses match | Join | Nearly the same camera on both sides? Change the angle or shot size, or continue from the previous clip's last frame (skill `video-prompting`) |
| Space falls apart when camera moves, axis crossed, teleporting, prop duplicated | Space and scale | One unchanging spatial map per scene? Axis, landmark distances, object counts written? |
| Face acts while body rests, dead eyes, extras synchronized | Performance | Goals and tactics? Reaction before line ends? Visible micro-event in each still stretch? |
| Dialogue, lip sync, timbre drift across shots | Dialogue and sound | Timbre block identical word for word? Non-speaking characters have still lips? |
| Person or object from previous shot bleeds in, extra person appears | Context | Body contains "before, same as above, continue from previous shot"? Only this shot's references attached? |
| The more you ban, the more it appears | Negative | Descriptive body contains "do not X"? Change to a positive state. |
| Rim light and studio light from sheet enter every shot | Sheet/shot boundary | Sheet has rim or studio light? Sheet delivers only identity, structure, true color. |

For evidence-based visual inspection, use skill `visual-review`; for layer-specific fixes use the matching skill or workflow method conditionally (skill `shot-craft` for contact, reactions, camera; skill `continuity` for an adjacent handover). Then climb five steps, **one step per round**: (1) **change wording**—description, units, viewpoint, locks; cheapest, and after the first failure only this step is allowed; (2) **change reference or asset** only when the same place fails a second time, because rebuilding the sheet after one failure rebuilds a good sheet three times; (3) **change parameters**—clips, duration, viewpoint, temporarily turn off generated audio for singing shots; (4) **change content**—when action cannot finish within duration or a complex action is mid-shot, go back to the storyboard: change transitional action into an already-arrived state, split two big actions; (5) **only work around** model priors (section 4).

Three rules: **patch only the failed part**, not the whole thing, because rewriting throws away what was right and makes versions incomparable; **read back the reference material, not the previous prompt**, because repeated misses mean the description has come loose from the material; **be able to say which layer is wrong before changing it**; if the text self-check passes but the result is still off, record generation bias, do not back-propagate into story changes, and do not promise that changing a few lines will definitely work.

## 3. Reroll with the same wording, or change

Can be rolled: slight composition offset, slightly off contrast ratio, hand height, action speed, random performance details—reroll the same wording. Cannot be rolled: identity drift, axis crossing or teleporting, floating or clipping, wrong lens character, reference composition inherited, text or watermark appearing, synchronized extras—change wording or reference. Gray zone: complex hands, multi-person dialogue, mirrors and water, crowded groups—split the shot first, then give it a small budget.

Four rules: **change one variable per round** (seed, one phrase, one reference, model switch); **for the first 2–3 attempts reroll the original wording** within the authorized batch to rule out randomness; **stop after three misses with the same wording**, then change wording, reference, or split the shot and recount three; **archive hits** and state what they anchor (face, light, geometry, or composition).

A low-resolution selection is not a final shot: record parameters → rerun at higher setting with same wording → check the face again under pass criteria. If the face collapses or skin turns waxy after upscaling, this line only holds at low resolution. Each reroll or plan change follows the authorized batch in `references/methods/canvasAndDelivery.md` section 3.

## 4. Model priors: current observations to recheck

The table records current observed model priors, not timeless laws; recheck them against the active model, its schema, and its active format file under `references/methods/formatRules/` before relying on a workaround. If two versions in a row have the same symptom, rule here first; if it hits, change structure rather than adding description.

| What you see | Observed prior | What to do |
|---|---|---|
| Flat light, brightened face | Fill-light prior | Semi-fixable: hard-code backlit exposure and allow deep shadow; if still flat, switch to side-backlight or night scene |
| The more you ban, the more it appears | Negation injects the concept | Fixable: change to positive sentences and bracket both sides |
| More than 15 people collapse to 3–5 | Crowds are countable individuals | Work around: crowd asset plus foreground extras, bodies at edges, no headcount |
| "Ultra-wide" deforms the face | Takes the widest stereotype | Work around: write degrees plus distance |
| Compound camera moves average out | Two camera moves in one shot | Work around: keep one main axis |
| Mouth off sync, refuses to sing | Capability gap | Work around: record track first, turn off generated audio, lock lip sync, lay track in post |
| Adjectives have no binding force | Decorative words expand sampling | Fixable: replace with checkable facts |
| Final clip only one or two seconds | Duration mechanism | Work around: rearrange clip count into an even split |
| Equipment words are ineffective | Video models do not understand equipment | Work around: write results for video; keep equipment words for images |

For anything ruled "work around", write the workaround into the production notes document under `docs/` and use it directly in the next version.

## 5. Stop-loss: see whether failures share a shape

Every time it fails in the same place (same shape) → change only that line of wording, not the structure. Every time it fails differently (different shapes) → simplify the shot, not the sentence: split it in two, remove one action, change the angle. If one shot goes through a dozen versions without passing, change the shot, not the sentence; it is beyond the model's capability boundary. After crossing stop-loss, do not submit the original wording again; deleting adjectives alone will not save a shot that cannot contain it.

## 6. Attribute a failure to one word first

When reworking, ask first: can this failure be attributed to **one word**? If yes, record it in the trigger-word ledger in the production notes document under `docs/`, and clean by word family, not individual word:

| Trigger word (word family) | What the model actually did | Change to |
|---|---|---|
| soft, gentle, softly | soft light, soft focus, soft shadows | low, light, small, faint |

Recording only a phenomenon such as "the eyes look fake" cannot be searched next time; recording only one word misses related forms such as "softly" when the log says "soft". The full easily-mis-triggered word table lives in `references/methods/promptWriting.md` section 6.

## 7. Solidify judgment into rules

The rule library is a scar log, not an aesthetic manifesto: only judgments of the form "a shot was wasted because this was not written" deserve codifying. Three questions before writing: will it recur across shots (record one-off cases only in the log); can it be tied to a specific block or slot (if you cannot answer "where to change it", do not write it); does it hold only for this film (write it into the production notes document under `docs/` in the Library; only across films may you propose improving this skill's methodology). Entries are always three-part: **symptom → fix → which block to put it in**. Append new entries; do not reorder or delete old ones. Writing a rule does not mean it is followed: periodically review a few passed prompts, patch rules that were not executed, and do not treat "written into the document" as "in effect".
