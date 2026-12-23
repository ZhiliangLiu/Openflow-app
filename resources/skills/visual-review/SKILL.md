---
name: visual-review
description: 'Inspect actual reference images, video clip frames, and generated outputs with view_reference to assign visual roles, resolve conflicts, sample handover frames, verify opening stills, and diagnose targeted repairs. Use for "check this image or shot", "inspect the references", "check if the face drifted", "pick a clean handover frame", or "review before adopting".'
metadata:
  version: "2.0.0"
  displayName: Visual review
  author: Openflow
---

# Visual review

Inspect actual reference images, sampled video clip frames, and generated outputs with read-only `view_reference` before assigning visual roles, wiring or adopting a result, or asking for a repair. It owns the `view_reference` interface and three review modes: reference conflicts, clip handover sampling, and generated output or opening-still checks.

## Inspect actual frames with `view_reference`

```text
view_reference({"canvas":"episode01","references":["alice/winter#image","shot08#first","shot08#at=70%","shot08#t=2.5s"]})
```

Call read-only `view_reference` with `canvas` for same-canvas nodes and 1-8 unbraced semantic addresses such as `entity/variant#image`, `media:imports/...`, `media:outputs/...`, `shot08#first`, `shot08#at=70%`, `shot08#t=2.5s`, `shot08#f=24`, or `shot08#last`. Reuse images already visible and unambiguous in context; re-inspect only when an image changed, is missing or offloaded, or is ambiguous. Pass plain addresses without `@{...}` braces.

Viewing is read-only and separate from binding media, generating, or adopting a result: it adds no input slot, spends no compute, and authorizes no retry. Only inspected pixels prove what a picture shows; a filename, description, or metadata never proves what a frame contains. Omitted items are explicit omissions and count as not inspected, and duplicates refer back to the earlier item. State omitted or unverified frames honestly instead of implying a full check.

## Reference inspection and conflict resolution

Use before choosing references, designing assets, blocking a shot, writing a prompt, or checking continuity.

For each address record **observed** facts that are actually visible (screen side, pose, gaze, contacts, wardrobe state, objects, landmarks, framing, view, light direction, color, readable text), **unknown** facts (occluded side, off-frame space, hidden hands, unreadable marks, motion/time), and separate **requested edits** as intent.

Never report measurements, cm, weights, kelvin, lux, or ratios read from an uncalibrated still as observed facts, since a still has no reliable scale or exposure calibration; label script values and proposed design targets as targets.

Inspect a named `entity/variant` first and use `default` only for unchanged identity or shared features, since a variant owns its changed state and must not be corrected back to default. When target media is missing or omitted, state the gap because text says what to look for, not what a picture contains. Reuse a visible correctly mapped selector, variant, or image before asking for a missing picture; generation cannot restore unseen detail.

State one role sentence per bound reference naming what it supplies and what it excludes, because unowned attributes let two references fight. Assign one visual role per reference with priority `current user instruction > target variant for its state > identity > space/action > optics/light > style`.

| Reference | Supplies | Keeps out |
|---|---|---|
| Character or variant | Face, age, build, identity anchors; current wardrobe, injury, and carried state | Camera, pose, room, shot light |
| Location | Room geometry, materials, landmarks, source positions | Camera angle, cropping, people, action, exposure |
| Prop | Structure, scale, material, persistent detail and state | Placement, holder, backdrop |
| Pose, contact, eyeline, camera, framing | Shot blocking, opening still, or shot prompt | Sheet pose, reference-photo framing |
| Light, grade, art direction | Shot lighting plan, location sources, style entity | Sheet light, identity, geometry, blocking |

| Conflict | Resolution |
|---|---|
| Two sources claim one attribute | Assign one owner and exclude the other; never average, because averaging blends incompatible facts |
| Named variant versus `default` | Target variant wins for its state; `default` supplies only unchanged identity and shared features |
| References disagree across layers | Apply `identity > space/action > optics/light > style` |
| Neither source wins | Ask which is canonical; disagreeing sheet panels resolve to the canonical approved or adopted image |
| Sheet artifacts versus shot plan | The sheet supplies the subject only; pose, camera, and light come from the shot |

Read a turnaround, multi-view, or 2x2 sheet as one identity or object from several views, not as a group or scene. Ignore labels, numbers, grids, dimension lines, arrows, swatches, captions, and watermarks, and keep neutral backdrop, panel layout, studio light, and sheet pose out of shots, because sheet artifacts otherwise leak into generated frames.

A blurred frame, closed eyes, or motion blur is not an identity source: inspect another selector (`#at=`, `#t=`, `#f=`, `#first`, `#last`) or reuse a sharper source. Crop or occlusion means reusing another visible view or marking the part unknown rather than inventing hidden parts. Keep base colors with the asset and light with the shot or location so a cast never repaints a surface. Low resolution, heavy stylization, or a multi-view sheet for one subject is a stated limit: reuse a correct single view or request a replacement.

Fix reference problems in order: a better visible selector or variant, explicit ownership and exclusions, a replacement request when nothing suitable exists, then regenerate or re-anchor only with explicit compute approval and inspect the new result before claiming a fix.

## Video clip sampling and handover analysis

Inspect selected frames from previous adopted clips and adopted stills to infer actual movement, pose, support, and handover state. Read the relevant script, storyboard, prior events, current and next beats, and last relevant appearances even when nonadjacent; confirm which adopted clip or opening still applies and pass `canvas` for local nodes.

1. Start coarse with adaptive `#at=` percentages where action likely changes (`#at=10%`, `#at=50%`, `#at=90%`); do not assume `#last` is the ending state.
2. Locate the motion boundary by comparing labeled frames for pose, contact, direction, or support change, then tighten around it (`#at=84%`, `#at=88%`, `#at=92%`) and switch to `#t=` or `#f=` once timing is known.
3. Request `#last` before evaluating the tail or claiming it is blurred, omitted, or different; tail frames are often motion-blurred, half-blinking, occluded, or past the beat, so read the returned index/time and inspect preceding crisp frames.
4. Track identity against a canonical image such as `alice/winter#image` in the same or a paired call, checking face shape, hairline, build, wardrobe, and anchors.

Report screen or world direction between consecutive labeled frames, separating camera motion from subject motion with fixed landmarks; give velocity or acceleration only from clear distinct samples and actual frame times, stating uncertainty.

Describe pose (torso facing, head/gaze, hands and grip, object orientation, contact), support foot and weight shift (write `support foot uncertain` when feet are cropped, occluded, or blurred).

Describe handover state: ending position and facing, hands and contact, held objects and count, prop state, action progress, gaze and performance, camera/framing/axis/light state, direction and velocity at the cut, persistent prior state.

Label each inference **observed** (clear sampled frame with address and index/time), **inferred** (movement supported by consecutive frames), **uncertain** (blur, occlusion, crop, or too few samples), or **unchecked** (not inspected). A sampled ending is only the last inspected state, not proof of the true final frame; sparse samples do not prove smoothness, continuous contact, lip sync, audio quality, or absence of flicker or hand artifacts.

Distinguish valid realized variation (a different but valid pose, timing, contact, or blocking that can be matched) from generation errors (identity drift or swap, missing or extra prop, wrong plot event). A drifted frame is not a reliable handover: `long-video-chaining` says when an earlier frame is safe and when to cut or re-anchor instead. Never adopt identity drift or a plot mistake as canon.

## Three review tiers

Review in this order, because a later tier cannot repair an earlier one:

1. **Single shot**: closed questions per clip (next section).
2. **Seam**: every join between neighboring clips (**Joins** below). The user can see and play the same join in the Seam inspection dialog (`seam_review`, `接缝检查`; a dialog, not a tool).
3. **Full episode**: ask the user to watch the Assemble film preview once without stopping, and check hook, rhythm, total duration, voice consistency, and states carried across scenes. You cannot watch it, so mark these Uncertain until the user answers.

Give every rejected item one reason code, the earliest cause rather than the most visible symptom, and record it in the generation-attempt ledger (`workflow` reference `references/methods/canvasAndDelivery.md` section 5), so repeated failures of one kind can be counted:

| Code | Covers |
|---|---|
| `identity` | Face, age, build, wardrobe or variant is wrong, or people are swapped |
| `location` | Geometry, landmarks, scale, light direction or prop placement drifts |
| `contact-action` | Contact, grip, support, weight, handover or action is wrong or unfinished |
| `audio-lipsync` | Line, voice, timing, lip sync or phantom speech is wrong |
| `pacing` | Beat, cut point, shot length or hook misses the planned rhythm |

A leaked label, watermark or sheet artifact takes the code of the layer it damages.

## Generated output and opening-still review

Look first and compare second, because a reviewer who starts from the plan tends to see the plan. Before accepting a result or asking for a repair, inspect actual frames with `view_reference`, starting with the opening or `#first` plus representative adaptive samples; for video also sample around the motion boundary and near the end, and request `#last` before claiming the tail is blurred. Write down what is visible: how many people, who stands in front of whom, which way each torso and face points, what touches what, and what each hand holds.

Then turn the storyboard row (opening state, action, ending state, dialogue, assets), or the approved prompt when there is no row, into 5–8 closed questions, and answer each from the frames with **Pass**, **Fail** or **Uncertain** plus the frame address. A closed question about one visible fact keeps a reviewer from approving a general impression. Ask about what this shot could get wrong: identity and count, positions and facing, contact and hands, wardrobe and props, ending state, light, scale and landmarks, and text. For example:

| Question | Verdict | Frame |
|---|---|---|
| Is the man in the navy sweater behind the woman in the grey coat? | Pass | `shot02#at=50%` |
| Do both torsos point to frame left in the last frame? | Fail | `shot02#last` |
| Do her lips match the line? | Uncertain | playback |

Compare with the original intent, not with the last attempt, because a chain of repairs drifts. Still frames cannot settle camera motion, lip sync or acting nuance: mark those Uncertain and ask the user to play the clip.

**Joins.** A clip that passes alone can still fail beside its neighbors. Before the clips are assembled, view the last frame of each clip next to the first frame of the following one, up to four joins per call (`["shot01#last","shot02#first","shot02#last","shot03#first"]`): a continuation matches in everything, a cut keeps positions, contact, props and the side of the frame each person faces, while the framing or angle visibly changes. Ask only whether it changed; a still does not give the angle in degrees, so do not estimate whether a cut reaches 30. After replacing a clip, check the joins on both of its sides again, because a fix for one can break the other.

A question whose frames were not inspected is Uncertain, with the missing sample named. Never merge distinct failures into "looks wrong" because each dimension needs a targeted repair, and use the earliest concrete failure as the repair target while keeping passing dimensions unchanged.

| Failed dimension | Minimal targeted repair |
|---|---|
| Identity | Keep framing, pose, and light; fix only the face with an approved face re-anchor from the canonical reference per `long-video-chaining` Topology B |
| Space and scale | Repair positions, depth, landmarks, shot size or frame share, and same-depth anchors with `shot-craft`; leave passing blocks unchanged |
| Light | Repair the named layer: base color on the asset, source direction and shadows from geometry, exposure priority in the lighting wording, or cast in style treatment |
| Pose and contact | Repair action wording, hand contact, support, and weight transfer with `shot-craft` and `continuity`; keep identity and framing |
| Cleanliness | Remove sheet artifacts, labels, watermarks, or leaked text by fixing the reference selector or prompt wording before regenerating |

Verify an opening still before wiring it as a `first-frame` role:

| Check | Passing state |
|---|---|
| Identity | Each face is the intended character (not swapped or averaged) with anchors kept and no unexpected person; one identity source per face, because a competing description averages the face away |
| Pose | Position, depth, facing, gaze, posture, hand contact and support, weight, and single props match the frozen opening pose before the first beat |
| Scale and perspective | Shot size, frame share, landmarks, and same-depth anchors match the plan without copied reference framing |
| Light and color | One coherent source direction, matching shadows, correct base colors and style, with no studio or sheet cast |
| Framing | Recognizable faces and interaction hands are visible and unobstructed, essentials are not cropped, and room remains for the first movement |
| Cleanliness | No sheet panels, labels, dimension lines, watermarks, invented text, or stray limbs |

Reconcile the written start pose to visible pixels: update the opening-state description to match the still rather than describing an unseen contact or gaze. Wire the approved still as a structured unbraced target (for example `<ref role="first-frame" target="keyframe07" />`) only when it passes.

Some models (such as MiniMax H3, Seedance, and Google Gemini Omni in some modes) reject reference roles alongside a first or last frame, so check the node schema: a first-frame-mode node cannot bind a reference for anyone absent from the still, which is an inability to bind references rather than a claim that a later entrance is impossible. Keep the still and its inspection verdict with the shot.

## Repair discipline

- Fix only the failing dimension: keep passing block wording, references, model, and parameters word for word instead of rewriting the whole prompt or rerolling the frame for one wrong detail, because a rewrite can lose details that already passed.
- Change the cheapest layer first per `workflow` reference `references/methods/generationAndRevision.md`: wording, then reference or asset only after the same failure repeats, then parameters, then storyboard content; model priors and how to read repeated failures live there.
- Inspection is not authorization, and only the user adopts a result. Before any regeneration, rerun, or extra sample, confirm count, model, prompt, references, and specs stay inside the user's explicit batch; a changed prompt, model, or spec, added quantity, or failure rerun needs fresh compute confirmation (give a cost estimate only when reliable, otherwise state compute is unknown). Authorization and delivery evidence follow `workflow` reference `references/methods/canvasAndDelivery.md`.
- After an authorized repair, inspect the new actual frames for both the repaired dimension and previously passing dimensions, and record the verdict and evidence.
- Stop after 4 repair rounds on one shot and hand the decision to the user. A round changes something and inspects the result; rerolls of the same wording inside the authorized batch are not rounds. When the same question fails in 2 rounds in a row, stop rewording: change the input (another reference, a composed still as a frame) or split the shot, because the wording is not what the model is missing.
