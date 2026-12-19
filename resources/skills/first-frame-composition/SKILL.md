---
name: first-frame-composition
description: 'Combine multiple references into a consistent opening frame ready for action.'
metadata:
  version: "1.0.0"
  displayName: First-frame composition
  author: Openflow
---

# First-frame composition

Use when an image combining several references must open a video clip or feed a `first-frame` role, or when an existing opening still needs to be approved, reconciled or repaired before motion. This skill owns assembling and verifying the opening still; reference inspection is in `reference-analysis`, selector/role binding in `reference-binding`, body placement in `character-blocking`, and the opening-frame acceptance gate lives here.

## Method

1. **Inspect the actual reference pictures by address.** Call `view_reference` on what you intend to composite (for example `{"canvas":"episode01","references":["alice/winter#image","bob#image","media:imports/cafe-ref.png"]}`). Viewing is read-only and does not bind a generation slot. Confirm what each picture actually shows; list omissions and unknowns. The named target variant takes precedence over `default` for its state. Never claim a face, landmark or prop was checked from metadata, and never carry a sheet's annotation/grid/background/light into the frame.

2. **Choose one owner per attribute before binding.** Pick the character reference(s) that supply identity and current state, the location reference that supplies room geometry and practical sources, the prop reference that supplies structure/state, and the style reference for art direction. Give each one an explicit role sentence and exclusion: character owns face/hair/build/current clothing, not camera, pose or light; location owns layout/materials/landmarks, not camera angle or framing; prop owns shape/scale/state, not holder or placement; style owns rendering/grade, not identity, blocking or shot light. Bind through `reference-binding`, respecting `protocol/mentions` grammar and `protocol/gen-node` roles/capacity/exclusive groups. Use `#image` for a character whose face must come only from its picture, with two to four distinguishing/current-state anchors in prose; use target variant addresses; never hand-write native markers.

3. **Design the opening frame as a frozen moment before action.** Start from the scene's spatial map and blocking, then choose camera position, lens, shot size, framing and light with `cinematography`, `spatial-composition` and `lighting-and-color`. Put every person and prop the clip opens with into the frame, in opening pose and state: count them, place them on depth layers, show faces that must stay recognizable (visible, unobstructed, not tiny), state hand contacts/support, and keep a clear path and room for the first movement. Describe the opening pose, not the action that follows. State one consistent light direction and color relationship; leave no unexplained extra people, duplicated props or cropped hands that carry the interaction. Some models (for example MiniMax H3, Seedance and Google Gemini Omni in some modes) reject reference roles together with a first/last frame — check the node's schema; anything missing from this still cannot be added by those video nodes later.

4. **Write the image prompt in Openflow form.** Keep it focused on this frame: style reference if the image type needs it, bound references, room landmarks, camera, subject positions/facing/gaze, hand contacts, scale anchors, light and opening state. Do not repeat the same reference as both inline prompt text and a structured input; structured targets are unbraced (`target="keyframe07"`). When editing an existing node prompt in prompt-help, call `propose_prompt` once with the complete repaired prompt instead of writing files. Keep the prompt concise and positive; omit negative clauses unless the model schema has a negative field. For a node XML recipe, for example:

   ```xml
   <image-gen id="keyframe07" name="Keyframe 07">
     <params provider="studio" model="image-preview" />
     <inputs>
       <ref role="style-reference" target="ink/default" />
     </inputs>
     <prompt>Medium two-shot at the cafe table. On frame left, @{alice/winter#image} faces frame right, right hand on the cup handle, thumb on top; on frame right, @{bob#image} faces frame left, left palm flat under the cup base. The single upright cup is at chest height between them, both elbows bent, both already sharing its weight. @{media:imports/cafe-ref.png} supplies only the cafe layout and counter, not the camera; camera at the aisle end, eye level, fixed. Overcast window daylight from frame left lights the frame-left sides of both faces and the cup, shadows fall toward frame right. Clear aisle behind each actor.</prompt>
   </image-gen>
   ```

5. **Obtain compute approval, generate and adopt.** Asking before a generation batch is required: state subject count, model/specs, complete prompt, references and number of runs before running. After the user authorizes, generate the still, review candidates and adopt the chosen result. Generation alone does not prove the frame is correct.

6. **Inspect the adopted still with `view_reference` before wiring video.** Call the read-only view on the actual adopted still, for example `{"canvas":"episode01","references":["keyframe07"]}`, and read the returned image, actual source and any omission. Check against the intended facts:
   - **Identity**: each visible face belongs to the intended character, is not swapped or averaged, and keeps the two to four anchors; no unexpected person.
   - **Pose and blocking**: each actor is at the stated screen/world position, depth layer, facing, gaze and posture; hand contacts and support match (for example Alice's right hand on the handle, Bob's left palm under the base); weight and balance read; the cup/prop is single.
   - **Scale and perspective**: shot size, frame share, same-depth comparison and landmarks hold; no copied reference framing.
   - **Light and color**: one coherent source direction, matching shadows, base colors and palette/style; no studio rim light or sheet cast.
   - **Framing and readiness**: faces/hands are visible enough, nothing essential is cropped/occluded, opening pose is before the first beat, and clear room is left for movement.
   - **Cleanliness**: no sheet panels, labels, dimension lines, watermarks, invented text or stray limbs.

7. **Reconcile the start pose or repair defects before motion.** If the still is correct but the written opening pose differs, update the opening-state description to match what is actually visible — never describe a hand contact or gaze that the picture does not show. If the still has a defect, fix its root cause first: wording/blocking/ownership, then reference or asset, then a re-anchor pass for a wrong face; follow the `workflow` reference `references/methods/generationAndRevision.md` triage ladder and re-inspect the new still with `view_reference`. Use `visual-review` to diagnose image defects and action/frame symptoms, and `motion-design` to check whether the opening pose can transition naturally with plausible weight, contact and timing. Re-check after any re-roll or repair; do not claim a defect is fixed from prompt text alone.

8. **Wire the approved still as `first-frame` only when it passes.** Use a structured unbraced target, for example `<ref role="first-frame" target="keyframe07" />`, and do not combine it with reference roles on a model with exclusive role groups. The video prompt's opening state must match the inspected still, and the video format rules belong to `video-prompting`/`protocol/gen-node`. Keep the still and its inspection verdict recorded with the shot so later revisions know what was actually approved.

## Pitfalls

- Omitting a person, prop or face the clip opens with and expecting video references to add it later on a first-frame-only model.
- Binding from names/descriptions without viewing actual references; using default instead of the target variant; letting a location reference dictate camera or framing.
- Unless a model requires it, combining `first-frame`/`last-frame` with reference roles; or writing `@{...}` inside a structured `target`.
- Bare character references expanding long descriptions that average the face, or several people without position-bound references.
- Describing action that follows as if it were the opening pose, or leaving no room for the first move.
- Approving an unviewed still, trusting a planned prompt value, or describing a pose/contact the actual image does not show.
- Letting sheet annotations, panel backgrounds, neutral studio light or extra views leak into the frame.
- Skipping compute approval before test stills/reruns.

## Checks

- [ ] Actual references and the adopted still were inspected with `view_reference`; omissions are stated; inspection is not confused with binding.
- [ ] Every opener (person, face, prop) is present and countable; each attribute has one owning reference.
- [ ] Opening pose, facing, gaze, depth, hand contacts and support are explicit and match the still.
- [ ] Scale/perspective, light direction/shadows, base colors and style agree across references.
- [ ] No essential element is cropped, hidden, tiny or occluded; room to move and first-beat separation hold.
- [ ] Any defect was diagnosed and repaired at its layer, then re-inspected; start pose was reconciled with the visible frame.
- [ ] `first-frame` binding is valid for the model and does not conflict with reference roles; compute approval was obtained before generation.
