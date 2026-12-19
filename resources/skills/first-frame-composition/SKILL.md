---
name: first-frame-composition
description: 'Combine multiple references into a consistent opening frame ready for action.'
metadata:
  version: "1.0.0"
  displayName: First-frame composition
  author: Openflow
---

# First-frame composition

Use when an image combining several references must open a video clip or feed a `first-frame` role, or when an existing opening still needs approval, reconciliation or repair before motion. Owns assembling and verifying the opening still; reference inspection is in `reference-analysis`, binding in `reference-binding`, placement in `character-blocking`; the opening-frame acceptance gate lives here.

## Method

1. **Inspect actual reference pictures by address.** Call `view_reference` on what you intend to composite, for example `{"canvas":"episode01","references":["alice/winter#image","bob#image","media:imports/cafe-ref.png"]}`. Reuse visible correctly mapped images; in prompt-help match attached images by `image_id`, and when an image handle is unavailable (no attached `image_id` or `lookup="view_reference"`), use the read-only lookup with unbraced semantic addresses to inspect the actual selected variant/media/frame. Viewing does not bind a generation slot, generate or adopt. Confirm what each picture shows; list omissions/unknowns; request missing pictures only after checking available selectors/variants. Target variant takes precedence over `default` for its state. Never claim a face/landmark/prop was checked from metadata, and never carry sheet annotation/grid/background/light into the frame.

2. **Choose one owner per attribute before binding.** Pick character reference(s) for identity/current state, location reference for room geometry/practical sources, prop reference for structure/state, style reference for art direction. Give each a role sentence and exclusion: character owns face/hair/build/clothing, not camera/pose/light; location owns layout/materials/landmarks, not camera angle/framing; prop owns shape/scale/state, not holder/placement; style owns rendering/grade, not identity/blocking/shot light. Bind through `reference-binding`, respecting `protocol/mentions` grammar and `protocol/gen-node` roles/capacity/exclusive groups. Use `#image` for a face sourced only from its picture with two to four distinguishing/state anchors in prose; use target variant addresses; never hand-write native markers.

3. **Design the opening frame as a frozen moment before action.** Start from the spatial map and blocking; choose camera position, lens, shot size, framing and light with `cinematography`, `spatial-composition` and `lighting-and-color`. Put every opener (person/prop) in the frame in opening pose/state: count them, place depth layers, keep recognizable faces visible/unobstructed/not tiny, state hand contacts/support, and leave path/room for first movement. Describe the opening pose, not the following action. State one consistent light direction/color relationship; no unexplained extra people, duplicated props or cropped interaction hands. Some models (for example MiniMax H3, Seedance and Google Gemini Omni in some modes) reject reference roles with a first/last frame — check the node schema. In such a mode the video node cannot bind a reference for anything absent from the still; that is an inability to bind references, not a claim that a later entrance is impossible. Keep every opener whose likeness/state must stay consistent in frame; describe a scripted later entrance in the prompt or handle it in its own segment with a usable reference.

4. **Write the image prompt in Openflow form.** Focus on this frame: style reference if needed, bound references, room landmarks, camera, positions/facing/gaze, hand contacts, scale anchors, light and opening state. Do not repeat a reference as both inline prompt text and structured input; structured targets are unbraced (`target="keyframe07"`). In prompt-help/prompt-only turns call `propose_prompt` once with the complete repaired prompt; never write files, generate, auto-adopt or touch unrelated nodes — only the user accepts/adopts. Keep wording concise and positive; omit negative clauses unless the schema has a negative field. Node XML recipe:

   ```xml
   <image-gen id="keyframe07" name="Keyframe 07">
     <params provider="studio" model="image-preview" />
     <inputs>
       <ref role="style-reference" target="ink/default" />
     </inputs>
     <prompt>Medium two-shot at the cafe table, camera fixed at eye level on the aisle side. On frame left, @{alice/winter#image} faces frame right, right hand gripping the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base. The single upright cup is at chest height between them, both elbows bent, both hands in shared contact; both look down at the cup. @{media:imports/cafe-ref.png} supplies only the cafe layout and counter, not the camera. Overcast window daylight from frame left lights the frame-left sides of both faces and the cup, shadows fall toward frame right. Both faces and hands are visible; clear floor behind each actor; no other people.</prompt>
   </image-gen>
   ```

   The still is the shared contact at the opening. The planned first beat stays out of it: Bob's left palm takes the weight, Alice releases the handle and withdraws toward herself (screen left), and Bob retains the cup.

5. **Obtain compute approval, generate and let the user adopt.** Before a generation batch state subject count, model/specs, complete prompt, references and number of runs. Only after user authorization generate the still, review candidates and present the chosen result; the user adopts it, never auto-adopt. A prompt-only turn proposes prompt text only and never generates, adopts or writes unrelated files. Generation alone does not prove the frame is correct.

6. **Inspect the adopted still with `view_reference` before wiring video.** View the actual selected/adopted still, for example `{"canvas":"episode01","references":["keyframe07"]}`, and read the returned image, source and omissions. Check:
   - **Identity**: each visible face is the intended character, not swapped/averaged, keeping the 2–4 anchors; no unexpected person.
   - **Pose/blocking**: screen/world position, depth layer, facing, gaze, posture, hand contacts/support match (for example Alice's right hand on the handle, Bob's left palm under the base, both looking down at the cup); weight/balance read; the cup is single.
   - **Scale/perspective**: shot size, frame share, same-depth comparison and landmarks hold; no copied reference framing.
   - **Light/color**: one coherent source direction, matching shadows, base colors and style; no studio rim light or sheet cast.
   - **Framing/readiness**: faces/hands are visible enough, essentials not cropped/occluded, opening pose precedes the first beat, clear room to move.
   - **Cleanliness**: no sheet panels, labels, dimension lines, watermarks, invented text or stray limbs.

7. **Reconcile the start pose or repair defects before motion.** If the still is correct but the written opening pose differs, update the opening-state description to match what is visible — never describe an unseen contact/gaze. For a defect fix the root cause first: wording/blocking/ownership, then reference/asset, then a re-anchor pass for a wrong face; follow `workflow` reference `references/methods/generationAndRevision.md` triage ladder and re-inspect the new still. Use `visual-review` for image defects/action symptoms and `motion-design` to check the pose can transition with plausible weight/contact/timing. Re-check after authorized repair; never claim a fix from prompt text alone.

8. **Wire the approved still as `first-frame` only when it passes.** Use a structured unbraced target, for example `<ref role="first-frame" target="keyframe07" />`, and do not combine it with reference roles where the model has exclusive role groups. A previous clip's tail frame is not a composed opening still; keep it as an ordinary reference unless `long-video-chaining`'s per-clip decision tree qualifies it as a handover, or use it only as layout reference when composing this still. The video prompt's opening state must match the inspected still; video format rules belong to `video-prompting`/`protocol/gen-node`. Keep the still and its inspection verdict with the shot so later revisions know what was approved.

## Pitfalls

- Omitting an opener and relying on a reference a first-frame mode cannot bind; confusing the inability to bind references with impossibility of a later entrance.
- Binding from metadata without viewing actual references; using default instead of target variant; letting location reference dictate camera/framing.
- Combining first/last-frame with forbidden reference roles, braces in structured targets, inline + `<inputs>` duplicates, bare character refs, or unpositioned multiple people.
- Describing following action as the opening pose, leaving no first-move room, approving an unviewed/unadopted still, leaking sheet artifacts, or auto-generating/adopting/writing files in prompt-help/prompt-only turns without compute approval.

## Checks

- [ ] Actual references and adopted still were viewed (or attached via `image_id`); omissions stated; viewing is not binding/generation/adoption; missing pictures were requested only after reusing available images.
- [ ] Every opener is present/countable; each attribute has one owner; roles/format syntax are valid.
- [ ] Opening pose, facing, gaze, depth, contacts/support match the still; the still is the shared-contact frame before planned release.
- [ ] Scale/perspective, light/shadows, base colors and style agree; essentials are visible; room to move and first-beat separation hold.
- [ ] Defects were repaired at the right layer and re-inspected; start pose reconciled; compute approval/user adoption respected; `first-frame` binding valid; the only limitation claimed is inability to bind references, not impossibility of later entrance.
