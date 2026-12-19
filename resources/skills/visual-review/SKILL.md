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

Use after an image or video result exists, before accepting it or asking for a repair. Inspect actual generated frames against intended visual facts, report what passed or failed with evidence, and diagnose only the failing dimension. Owns visual-fact inspection and repair targeting; budgets, retry ladders, reroll limits and rule logging belong to `workflow` method `generationAndRevision` (`references/methods/generationAndRevision.md`); direct frame-by-frame motion inference belongs to `video-analysis`.

## Inspect actual frames with `view_reference`

```text
view_reference({"canvas":"episode01","references":["alice/winter#image","shot08#first","shot08#at=50%","shot08#at=90%"]})
```

Call read-only `view_reference` with 1–8 unbraced semantic addresses, never wrapped in `@{...}`; `canvas` is required for local nodes (`shot07`, `keyframe07`, `shot08`), while entity, variant and `media:imports/...` addresses are accepted. Selectors are `#first`, `#last`, `#f=0`, `#t=2.5s`, `#at=50%`: use percentages before timing is known, then the returned frame index/time for `#t=`/`#f=` or closer `#at=`. The return is ordered and labelled with each source address, actual frame index/time and available video facts; omitted items are explicit omissions and count as not inspected, and duplicates refer back to the earlier item. Reuse labelled images already current in context; request only missing, stale or ambiguous frames.

Viewing does not bind media, adopt a result, spend generation compute or authorize a retry; keep compute approval gates intact and leave adoption to the user. Never claim visual inspection from prompt text, metadata, filename, path, earlier summary or a successful generation return: only viewed pixels prove what a frame shows. If unavailable, omitting an item, or returning unclear frames, state exactly what was not checked. Sparse sampled frames are evidence at those frames only; they do not prove smooth motion, continuous contact, lip sync, audio quality, or absence of flicker/hand artifacts — mark temporal or audio facts unchecked unless reviewed in playback or validated samples.

## Review procedure

1. **Write intended facts before looking.** Derive checkable facts from the approved prompt/storyboard, canonical reference images and actual adopted opening image or previous clip ending: identity and count, positions and facing, wardrobe/prop state, action phase, hand contact, gaze and reaction, camera framing/angle/movement, lighting and exposure, relative scale and landmarks, style, text/numbers.
2. **Inspect the real result.** View actual generated frames with `view_reference`, starting with the opening or `#first` and representative adaptive samples. For video compare against the actual adopted opening image or previous ending (last clearly inspected sampled state, not assumed true end), sample around the motion boundary and near the end; do not rely on `#last` alone, and request `#last` before claiming it is blurred. Let `video-analysis` own closer sampling when continuity or motion inference is at stake.
3. **Judge by dimension with evidence.** Record Pass, Fail, Uncertain or Unchecked with sample address and actual frame index/time for each dimension; never merge distinct failures into "looks wrong". Use the earliest concrete failure as the repair target and keep passing dimensions unchanged; if inspection is inconclusive, name the missing sample instead of guessing.

| Dimension | Verify | If it fails, work on |
|---|---|---|
| Identity and count | Same canonical person/variant face, hair, build, wardrobe, injury; right people, props, counts; no extras/swaps | Character-design or asset references; re-anchor a wrong face per `long-video-chaining` Topology B |
| Space, scale, contact | Positions, facing, depth layers, landmarks, perspective, relative scale, occlusion, hand/object support, no floating/clipping | `spatial-composition`, `character-blocking`, `motion-design` |
| Camera and optics | Shot size, viewpoint, lens character, framing, axis, screen direction, movement; camera changes separate from subject action | `cinematography`, `shot-continuity` |
| Motion and physics | Opening state matches actual opening image; direction, weight, support, contact, object behavior, occlusion state, timing | `motion-design`, `shot-continuity` |
| Performance and gaze | Objective/beat visible, eye path, reaction timing, non-speaking lips/breathing, expression readable for shot size | `performance-direction` |
| Light and color | Key source/direction, shadow direction, exposure priority, contrast, palette, continuity with adjacent shots | `lighting-and-color` |
| Style and rendering | Frozen art style/medium, materials, line/surface treatment, no unintended drift | `visual-style`, `reference-binding` |
| Continuity and handover | Adjacent pose, contact, prop state, gaze, camera state, lighting state and actual opening match sampled handover | `shot-continuity`, `narrative-continuity`, `video-analysis` |
| Format and source | Semantic references and required format restrictions; no leaked notes, markers, watermarks or unintended text | `video-prompting`, `image-prompting`, `reference-binding` |

The table is a diagnostic pointer, not a load prerequisite; load a target skill only when that repair is needed.

## Repair discipline

- **Fix only the failing dimension.** Keep passing block wording, references, model and parameters word for word; do not rewrite the whole prompt or reroll the whole frame for one wrong detail.
- Change the cheapest layer first per `workflow` method `generationAndRevision`: wording, then reference or asset only after the same failure repeats, then parameters, then storyboard content; model priors and stop-loss stay there. For a wrong face when framing, pose and light pass, use an approved face re-anchor changing only identity per `long-video-chaining` Topology B; for wrong hand contact/pose repair action wording with `motion-design`; for a wrong adjacent state repair continuity/handover wording or chosen handover frame with `shot-continuity`.
- **No unauthorized retries.** Inspection is not authorization. Before any regeneration, rerun or extra sample, check count, model, prompt, references and specs remain inside the user's explicit batch; a changed prompt/model/spec, added quantity or saved failure rerun outside that batch needs fresh compute confirmation (give a cost estimate only when reliable, otherwise say compute unknown). Never rerun automatically because a frame failed, and never promise wording change will certainly fix a model bias.
- After an authorized repair, inspect the new actual frames again for both the repaired dimension and previously passing dimensions, record the verdict and evidence, and if the same failure repeats follow the workflow stop-loss and model-prior rules instead of stacking retries.

## Pitfalls

Claiming a result was checked without `view_reference` or ignoring an omitted item; re-requesting already-current labelled images; comparing against intended opening instead of actual adopted image/sampled ending or equating sampled ending with true end; accepting a result because a file exists or generation tool returned success; treating sparse samples as proof of smooth motion, stable identity in motion, lip sync or audio; reporting "looks off" without naming failing dimension and frame evidence; rewriting passing blocks, changing model or rerolling everything for one failing detail; retrying without checking authorization or repeating the same wording instead of using stop-loss; replacing actual evidence with a story rewrite or silently adopting a clear identity/plot error.
