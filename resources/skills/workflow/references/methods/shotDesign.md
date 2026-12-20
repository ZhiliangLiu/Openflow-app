# Shot design

The visual decisions for every shot in S4: viewing task, shot size and focal length, composition first, whether to move, and how people stand in space. Independent of model. Craft is owned by skill `shot-craft` (camera, lens, framing, axis, movement, composition, staging, blocking, scale, first-frame composition, light, color); inspection and diagnosis by skill `visual-review`; story and shot continuity by skill `continuity`; multi-segment chaining by skill `long-video-chaining`. This method owns workflow decisions, stage order, and starting values; load a target skill directly only when its dimension is in scope.

## 1. Give the shot a viewing task first

The first decision is not shot size or camera movement, but **what the audience must understand at this moment**. Write that sentence, then find the action, face, object, or spatial relationship that carries it. Work backward from the viewing task through simultaneous content, camera position and shot size, composition, movement, and visible end state; if you cannot say what the audience should understand, no decision has been made.

## 2. Choose shot size by information range

Choose shot size for the information the shot carries — geography and scale, routes and whole-body action, body-object interaction, two-person relationships, reactions and dialogue, or a decisive detail — not emotional intensity alone. Keep meaningful hands, props, and targets in frame; vertical formats favor medium/close framing and foreground-background depth. Detailed choices are in skill `shot-craft`.

## 3. Composition: write a draft without jargon first

Write which people and objects must appear together, which anchor each occupies, and what the audience should understand from their relationships; test mutual relationships, where the eye goes first, and whether empty space supports the next route. Only then choose a layout; moving characters to fill a composition treats composition as posing. Use skill `shot-craft` for scale, perspective, depth, occlusion, and contact.

## 4. Movement: decide whether to move first

When fixed framing presents the change clearly, keep the camera fixed. If moving, state what new information the movement adds or how the viewing relationship changes, plus start and end framing. Use one primary movement axis; compound moves need stages and a reason. Movement texture can be "slight natural shake" or "steady lateral follow"; do not pile up equipment names. Use skill `shot-craft`, and verify the active model format before writing — for example Seedance may turn an in-shot push-pull or zoom into a hard cut plus moving camera or split into two generations, while MiniMax H3 can use its camera vocabulary directly.

## 5. Spatial map before storyboard

**Order cannot be reversed: floor plan first, then blocking; blocking first, then storyboard.** The map is a contract: write it once per scene and paste it verbatim into every shot; rewriting it is a different map. Its length comes from naming things, not adjectives.

**Real placement before frame left and right**: establish relationships among characters, props, light sources, and routes from landmarks, then decide where this shot views them from, and only then convert to frame left/right, front/back. After a reverse angle or move, recheck sightlines, entry directions, and occlusion; real placement must not be rearranged without reason. Distinguish own left hand from frame left; changing which hand holds an object needs an action, and injuries and clothing must not mirror. For blocking, eyelines, reachable interactions, staging, depth, occlusion, and contact use skill `shot-craft`; handover state across shots uses skill `continuity`.

## 6. Orientation, axis, distance

Write camera position with world anchors plus the character's own side ("at the end of the bar away from the entrance", "from his front right"); avoid frame-relative "lower left corner". Fix the axis in one sentence: which side the camera stays on, who is always frame left/right, never crossing without visible movement or re-establishing space. Write torso and gaze separately; models tangle combined instructions. Write distance as a checkable constraint ("within 1 meter", "back against the wall"); a distance change is a beat change. For each person in a blocking shot record screen/world position, distances, torso orientation, gaze direction, movement direction, and depth layer; camera and axis details are in skill `shot-craft`.

## 7. Focal length: choose the purpose first, then write the result

Set the purpose first (geography, action in environment, neutral documentary perspective, portrait, emotional close-up, distant observation), then express it as a **visible result** — field of view/diagonal degrees used consistently, camera distance, perspective expansion/compression, depth of field and focus plane, background blur — rather than lens model or aperture; video models respond better to visible light, geometry, and lens result than equipment names. Do not cram details into an ultra-wide angle or a crowd into a telephoto; split inserts when one shot needs faces, geography, and macro detail. Use one angle convention consistently or delete degrees; rewrite empty or self-contradictory lens words ("wide-angle close-up", "telephoto full shot", bare "extreme long shot") as viewpoint + distance + result. Applying focal choice to framing is in skill `shot-craft`.

## 8. Scale

When scale has only one source the model invents one per shot. **Write the scale trio together**: real size (known or proposed), subject's share of the frame, and a same-depth comparison object plus a body landmark. Clamp height from both ends, use relative comparisons when no dimension exists, and keep the comparison object at the same depth. For non-human scale combine absolute size, a part analogy, relative silhouette, and a framing test rather than "huge". More than 15 people: crowd as asset, a few foreground extras, bodies at frame edges, no headcount. Write prop counts frame by frame and name exclusions with precise counts. Deeper perspective, occlusion, and contact rules are in skill `shot-craft`; scale wording in prompts is in skill `image-prompting`.

### Scale with several references

Reference images supply identity, shape, and material only, never size or framing: a portrait close-up makes a person huge and a wide location reference makes furniture small. Before writing scale, inspect actual references with skill `visual-review` (reuse visible correctly mapped images; request only missing or ambiguous frames; viewing is read-only and separate from binding or generation) and never guess unseen contents. List fixed-size objects visible in the location image, note each character reference's framing, and choose comparison anchors only from visible objects or script; script, entity descriptions, or known facts override guesses; proposed labels are targets, not observed measurements.

Every shot combining a person with a location or prop reference states in the prompt body: shot size and camera distance; the person's share of frame height; and a comparison against a fixed-size object at the same depth, in centimeters plus a body landmark (or relative body-landmark comparison when size is unknown). When person and object are at different depths, state both distances from camera instead of comparing heights. Prefer a full-body character sheet over a face close-up for full-body shots; `references/methods/formatRules/assets.md` requires consistent full-body scale. Write derived values as positive scene facts, not "in the reference picture...", and add no objects the image and script do not contain. If no image can be viewed, say so and fall back to script anchors.

### First frames

Distinguish the image jobs: a **composed opening keyframe** is a generated, inspected still of what frame 0 should look like and the normal `first-frame` source; character portraits/canonical looks, location or scene sheets, and prop sheets are `reference-image` assets; the previous clip's tail frame is an ordinary reference by default. Skill `long-video-chaining` owns the per-clip decision tree, continuous-take conditions, face inventory, schema-gated exceptions, and handover wiring.

When a shot needs a controlled opening, build a composed opening keyframe with an image model using location and character references plus scale wording; inspect the result with skill `visual-review`, regenerate only after fixing the failing dimension, then drive the video from the approved image with the `first-frame` input role. When a new clip opens with a new face from frame 0, include everyone in that still using canonical portraits plus the tail frame as layout reference. Use skill `shot-craft` for opening-frame acceptance and skill `image-prompting` section "First frames and multi-reference composition" for wording. When composition, scale, and light pass but a face is wrong, do not reroll the whole frame — run an approved image-gen re-anchor pass keeping framing, pose, and light while restoring the face from `@{character#image}` as described in skill `long-video-chaining` (Topology B). Approvals and retry discipline follow `references/methods/generationAndRevision.md`; compute authorization follows `references/methods/canvasAndDelivery.md` section 3, and a successful file return is not acceptance.

## 9. Common failures

Triage visual symptoms by dimension in skill `visual-review` (identity, camera/optics, action, space/scale, light, performance, continuity) and use `references/methods/generationAndRevision.md` for the retry ladder, current model priors, and stop-loss; do not rewrite passing blocks to chase one dimension.
