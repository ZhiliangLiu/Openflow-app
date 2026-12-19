---
name: visual-review
description: 'Inspect generated images and video frames against intended visual facts and diagnose repairs.'
metadata:
  version: "1.0.0"
  displayName: Visual review
  author: Openflow
---

# Visual Review

## Scope

Use after an image or video result exists, before accepting it or asking for a repair. Inspect the actual generated frames against the intended visual facts, report what passed or failed with evidence, and diagnose only the failing dimension. This module owns visual-fact inspection and repair targeting. Budgets, retry ladders, reroll limits, and rule logging stay with the workflow method `generationAndRevision` (`workflow` reference `references/methods/generationAndRevision.md`); direct frame-by-frame motion inference is in the `video-analysis` skill.

## Inspect actual frames with `view_reference`

Use the read-only interface:

```text
view_reference({"canvas":"episode01","references":["alice/winter#image","shot08#first","shot08#at=50%","shot08#at=90%"]})
```

- Pass 1–8 unbraced semantic addresses; do not wrap them in `@{...}`. `canvas` is required for local nodes (`shot07`, `keyframe07`, `shot08`); entity, variant, and `media:imports/...` addresses are also accepted.
- Supported selectors: `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%`. Use percentages before timing is known; after the result provides actual frame index/time, use `#t=`, `#f=`, or closer percentages.
- The return is ordered and labelled, with each item's source address, actual frame index/time, and available video facts. Items omitted from the result are explicit omissions; duplicates refer back to their earlier item. Treat an omission as not inspected.
- Reuse labelled images already returned in the current context when they are still current; request only missing, stale, or ambiguous frames instead of re-inspecting everything.
- Viewing does not bind media to generation, does not spend generation compute, and does not authorize a retry. Keep all compute approval gates intact.
- Never claim visual inspection from prompt text, metadata, a filename, a file path, a prior summary, or a successful generation tool return. If the interface is unavailable, omits an item, or returns unclear frames, state exactly what was not checked.
- Sparse sampled frames are evidence at those frames only. They do not prove smooth motion, continuous contact, lip sync, audio quality, or the absence of flicker or hand artifacts. Mark those temporal or audio facts unchecked unless the result was reviewed in playback or at validated samples.

## Review procedure

1. **Write the intended facts before looking.** Derive checkable facts from the approved prompt/storyboard, the canonical reference images, and the actual adopted opening image or previous clip ending when continuity applies. Include identity and count, positions and facing, wardrobe/prop state, action phase, hand contact, gaze and reaction, camera framing/angle/movement, lighting and exposure, relative scale and landmarks, style, and text or numbers if any.
2. **Inspect the real result.** View the actual generated image or video frames with `view_reference`. Start with the opening or `#first` and representative adaptive samples. For video, compare against the actual adopted opening image or previous ending (the last clearly inspected sampled state, not an assumed true end) and sample around the motion boundary and near the end; do not rely on `#last` alone, and request `#last` before claiming it is blurred. When continuity or motion inference is at stake, sample closer as described in the `video-analysis` skill.
3. **Judge by dimension, not by impression.** For each item record Pass, Fail, Uncertain, or Unchecked with the sample address and actual frame index/time as evidence. Do not merge distinct failures into "looks wrong".
4. **Localize the failing dimension.** Use the earliest concrete visual failure as the repair target; keep every passing dimension unchanged. If inspection itself is inconclusive, say what sample is missing instead of guessing a repair.

| Dimension | What to verify | If it fails, work on |
|---|---|---|
| Identity and count | Same canonical person/variant face, hair, build, wardrobe, injury; correct people, props, and counts; no extras or swapped faces | Character-design or asset references; re-anchor a wrong face per long-video-chaining Topology B |
| Space, scale, and contact | Positions, facing, depth layers, landmarks, perspective, relative scale, occlusion, hand or object support, no floating or clipping | Spatial-composition, character-blocking, motion-design |
| Camera and optics | Shot size, viewpoint, lens character, framing, axis, screen direction, movement; camera changes separate from subject action | Cinematography, shot-continuity |
| Motion and physics | Opening state matches the actual opening image; direction, weight, support, contact, object behavior, occlusion state, timing | Motion-design, shot-continuity |
| Performance and gaze | Objective and beat visible, eye path, reaction timing, non-speaking lips and breathing, expression readable for the shot size | Performance-direction |
| Light and color | Key source and direction, shadow direction, exposure priority, contrast, palette, continuity with adjacent shots | Lighting-and-color |
| Style and rendering | Frozen art style and medium, materials, line or surface treatment, no unintended style drift | Visual-style, reference-binding |
| Continuity and handover | Adjacent pose, contact, prop state, gaze, camera state, lighting state, and actual opening image match the sampled handover | Shot-continuity, narrative-continuity, video-analysis |
| Format and source | Source uses semantic references and required format restrictions; no leaked notes, markers, watermarks, or unintended text | Video-prompting, image-prompting, reference-binding |

The table is a diagnostic pointer, not a requirement to load another skill: each target is conditional on the failing dimension. Load the relevant skill directly only when that repair is needed.

## Repair discipline

- **Fix only the failing dimension.** Keep the passing block wording, references, model, and parameters word for word. Do not rewrite the whole prompt or reroll the whole frame to repair one wrong detail.
- Change the cheapest layer first as described by the workflow method `generationAndRevision` (`workflow` reference `references/methods/generationAndRevision.md`): wording, then reference or asset only after the same failure repeats, then parameters, then storyboard content. Model priors and stop-loss rules remain in that method.
- For a wrong face when framing, pose, and light already pass, do not reroll the whole image; use an approved face re-anchor pass that changes only identity as described in long-video-chaining Topology B. For a wrong hand contact or pose, repair only the action wording with the `motion-design` skill. For a wrong adjacent state, repair the continuity/handover wording or the chosen handover frame with the `shot-continuity` skill.
- **No unauthorized retries.** Inspection is not authorization. Before any regeneration, rerun, or additional sample, check that the count, model, prompt, references, and specifications remain inside the user's explicitly authorized batch. A changed prompt, model, spec, added quantity, or saved failure rerun outside that batch requires fresh confirmation that it will use compute; give a cost estimate only when reliable, otherwise say compute usage unknown. Never rerun automatically because a frame failed, and never promise that a wording change will certainly fix a model bias.
- After an authorized repair runs, inspect the new actual frames again and check both the repaired dimension and the previously passing dimensions for regression. Record the verdict and evidence; if the repaired dimension still fails in the same shape, follow the workflow method's stop-loss and model-prior rules instead of stacking more retries.

## Example

Fictional `episode01`. Intended `shot08` opening pose comes from the sampled `shot07` ending (the last clearly inspected state, not an assumed true end): in a fixed medium two-shot at the cafe table, Bob (screen right) supports the single upright cup with his left palm, Alice (`alice/winter`, screen left) has her right hand withdrawn back toward herself at her side, both look at the cup, and overcast daylight enters from frame left on the same side as the previous shot.

After an authorized generation, inspect the actual result:

`view_reference({"canvas":"episode01","references":["alice/winter#image","bob#image","shot08#first","shot08#at=50%","shot08#at=90%"]})`

Illustrative verdict: identity and count pass at all sampled frames; camera and light pass; the cup stays upright and single. `shot08#first` fails only the handover/contact state because Alice's right hand is back on the cup handle instead of withdrawn. Report that evidence with the frame index/time. Repair only the handover and action wording or the chosen handover guidance with the `motion-design` and `shot-continuity` skills, keeping identity, references, camera, and light wording unchanged. Motion smoothness and audio remain unchecked from these sparse frames. Any rerun needs explicit compute authorization, and the new result is inspected again before adoption.

## Pitfalls

- Claiming a result was checked without calling `view_reference` or while ignoring an omitted item.
- Re-requesting labelled images that are already current instead of requesting only missing, stale, or ambiguous frames.
- Comparing against the intended opening image instead of the actual adopted image or sampled ending, or equating the sampled ending with the true end.
- Accepting a result because a file exists or a generation tool returned success.
- Treating sparse frame samples as proof of smooth motion, stable identity in motion, lip sync, or audio.
- Reporting "looks off" without naming the failing dimension and frame evidence.
- Rewriting passing blocks, changing the model, or rerolling everything for one failing detail.
- Retrying after a failure without checking authorization, or retrying the same wording repeatedly instead of using the stop-loss rules.
- Replacing actual evidence with a story rewrite when the real footage contradicts intent, or silently adopting a clear identity or plot error.

## Checks

- [ ] Intended facts were written before inspection; actual frames were viewed via `view_reference` with `canvas` for local nodes and unbraced addresses, reusing current labelled images and requesting only missing, stale, or ambiguous frames.
- [ ] Every verdict names a dimension, Pass/Fail/Uncertain/Unchecked state, sample address, and actual frame index/time where available.
- [ ] Omitted items and unavailable or unclear evidence are reported honestly.
- [ ] Temporal and audio claims are marked unchecked unless reviewed in playback or validated samples; sparse frames are not treated as proof of smoothness.
- [ ] The repair targets only the failing dimension and preserves passing wording and references.
- [ ] Any rerun or retry has explicit compute authorization within the approved scope; post-repair frames are inspected again for the fix and for regressions.
