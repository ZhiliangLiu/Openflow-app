# Shot design

The visual decisions for every shot in S4: what the audience should understand from this shot, which shot size and focal length to use, what to write in the composition first, whether to move, and how people stand in space. Independent of the model.

This stage method keeps the shot-design tables and checks used by the SOPs; the tables and lists here are starting examples, not fixed rules. The standalone owners are the `cinematography` skill (camera position, lens, framing, axis, movement), the `spatial-composition` skill (relative scale, perspective, depth, occlusion, contact), the `character-blocking` skill (staging, eyelines, reachable paths, interactions), the `first-frame-composition` skill (combining references into an opening frame ready for action), the `lighting-and-color` skill (light and color), the `shot-continuity` skill (matching adjacent shots and handover state), and the `visual-review` skill (inspecting generated frames and diagnosing the failing dimension). Load a target skill directly only when that dimension is in scope; these pointers are conditional and never recursive prerequisites.

## 1. Give the shot a viewing task first

The first decision for a shot is not shot size or camera movement, but **what the audience must understand at this moment**: do they learn before or after the character, should they come close or keep an observational distance. Write that sentence, then find the action, face, object, or spatial relationship that carries it.

Every shot must fall into one of three changes: a new event happens in the story; a character changes understanding or strategy; the audience gains new information. A shot that adds no information must state what it is waiting for — a result landing, a hesitation appearing; if you cannot say it, it is a wasted shot. You can work backward from a visual idea, but recheck six steps: viewing subject -> content that must be seen at the same time -> shot size and camera position -> composition -> whether to move -> which visible state to end on. Writing full shot size and camera movement while being unable to say what the audience should understand means no decision has been made.

## 2. Choose shot size by information range

Shot size is the switch for information range, based on the task this shot must contain rather than emotional intensity. These are starting examples, not fixed rules; adapt them to the shot, genre, and format.

| Shot size | What it primarily solves | Check when using |
|---|---|---|
| Extreme long shot | Geography, scale, ratio of people to environment | Small figures are still locatable; do not simultaneously require reading expressions or text |
| Long shot | Action route, situation, approach or departure | Environmental information genuinely affects this segment |
| Full shot | Complete body action, blocking, spatial limits | Hands, feet, target, and action results are all in frame |
| Medium shot | Dialogue, two-person relationship, body-object interaction | Hands and props that must be seen are not cropped |
| Close shot | Reaction, gaze, breathing, speech changes | Space is established; do not use a close shot to hide character repositioning |
| Close-up | Decisive detail of a face, hand, or key object | Specify the part and the information to read, and allow enough time for recognition |
| Extreme close-up | Concentrated viewing of very little information, or intentionally hiding the whole | The detail does not carry the spatial explanation of the whole scene |

When two actions must prove causality at the same time — who hands something to whom — do not cut into an isolated close-up that crops the hands. Vertical-screen films default to medium close shots and close-ups and use foreground-background depth instead of horizontal staging. For camera position, framing, and axis decisions, use the `cinematography` skill; the tables here remain the workflow reference.

## 3. Composition: write a draft without jargon first

First write: which people and objects must appear at the same time, which anchor each occupies, and what the audience should understand from their relationships. Then revise three times:

1. **Test mutual relationships**: spacing, orientation, size, and occlusion must make the relationship legible; do not crop the hands or the passage that carries the conflict.
2. **Simulate the audience's gaze**: when the frame is reduced, which object stands out first, can the eye find the action target next, and are clues exposed too early?
3. **Walk the action through the frame**: does the empty space support the next route, will the subject leave frame after moving, and has the relationship changed when the action stops?

Only then choose centered, symmetrical, rule-of-thirds, or another layout. Position has no fixed meaning by itself; moving characters to fill a composition treats composition as posing. For relative scale, perspective, depth, occlusion, and contact rules, use the `spatial-composition` skill when that dimension is in scope.

## 4. Movement: decide whether to move first

When a fixed camera can fully present the change, fixed is the correct answer. To move, state what new information the movement adds, how it changes the viewing relationship, and the start and end frames. Keep one movement axis per shot (X to Y); if a compound move is truly needed, state its stages and reason for the turn, and do not require mutually exclusive push-pull and pan-tilt simultaneously. For movement texture (handheld, stabilized follow), "slight natural shake" or "steady lateral follow" is enough; do not pile up equipment names.

Starting examples: where each of the ten movements is easiest to get wrong:

- **Pan (horizontal / up / down)**: the observation position does not translate, and a pan cannot be used to pass through occlusion.
- **Lateral move**: the observation position really changes; it is not the same as panning in place.
- **Push in / pull out**: state the start and end shot sizes and what is newly revealed, not just "slow emotional push".
- **Follow / retreat in front of a character**: whom it follows, from which side, and where it goes; the path cannot pass through walls.
- **Rise / fall**: state the height change and the visible result; do not add grand aerials to every scene.
- **Orbit**: needs established space to support it; screen direction must not be lost at the end.
- **Zoom**: the observation position does not change; it cannot substitute for camera movement, nor reveal an occluded object.
- **Dolly zoom**: subject size stays stable while background relationships change markedly; use only when truly needed.
- **Whip pan**: the blur must not swallow action or clues that must be seen clearly.
- **Axial rotation**: not an orbit, and not a fixed tilted composition.

For camera placement and coverage choices, use the `cinematography` skill. In the Seedance format, turn an in-shot push-pull or zoom into a hard cut plus moving the camera forward or back, or split it into two generations; the MiniMax H3 format can use its camera-movement vocabulary directly. Verify the current model's format rule before writing.

## 5. Spatial map before storyboard

**The order cannot be reversed: floor plan first, then blocking; blocking first, then storyboard.** The map is a contract between shots: write it once per scene and paste it verbatim into every shot in that scene; rewriting it once is equivalent to giving the model a different map.

The map has nine items: camera position, orientation, foreground, midground, background, landmark positions, character positions, movement paths, and light direction. Missing one means it is not finished. Its length comes from naming things, not adjectives — every piece of furniture, distance, and shadow direction is a checkable fact.

**Real placement before frame left and right**: establish actual relationships among characters, props, light sources, and routes from landmarks, then decide where this shot views them from, and only then convert to frame left and right, front and back. After a reverse angle or a move, recheck sightlines, entry directions, and occlusion: frame positions change with viewing direction, but real placement must not be rearranged without reason. Distinguish a character's own left hand from frame left; changing which hand holds an object needs an action, and injuries and clothing must not mirror on a reverse angle. For blocking paths, eyelines, reachable interactions, and staging detail, use the `character-blocking` skill; for relative depth, occlusion, and contact, use the `spatial-composition` skill.

## 6. Orientation, axis, distance

- Write camera position with world anchors plus the character's own side: "at the end of the bar away from the entrance", "from his front right". Do not write "lower left corner"; the model cannot tell the character's left from the audience's left and will mirror it.
- Fix the axis in one sentence: which side the camera is always on, A always frame left, B always frame right, never cross the axis. When a crossing is needed, use visible movement or re-establish space so the audience understands.
- Write torso and gaze as separate lines: "torso toward the window; eyes locked on her; only after the line ends does the head turn". Combined in one sentence, the model tangles them.
- Write distance as a constraint, not a distribution: "within 1 meter" and "back against the wall" are checkable; "nearby" and "beside" are not.

Take inter-person distance from four zones; a change in distance equals a change in beat: intimate < 0.5 m (love or violence), personal 0.5–1.2 m (trust), social 1.2–3.5 m (business or guardedness), public > 3.5 m (detachment or hierarchy). For each person in a blocking shot record seven facts: screen position, world position, distance to landmarks or others, torso orientation, gaze direction, movement direction, and depth layer. Shots without blocking (group scenes, direct-to-camera speech, product close-ups) need at least position, orientation, and gaze. For camera placement, framing, and axis decisions, use the `cinematography` skill; for reachable staging, the `character-blocking` skill.

## 7. Focal length: choose the purpose first, then write the result

The six focal-length bands are starting examples of purposes, not a scale from which to take arbitrary intermediate values. Set the purpose first, then choose the band; in the prompt, write the **visible result**, not the lens model or aperture values (video models barely respond to equipment words).

| Band (diagonal angle of view) | Purpose | Camera distance | Result you can write |
|---|---|---|---|
| About 107° | Large-scale geography, immersion | 0.5–0.8 m | Extremely deep depth of field, sharp throughout; foreground objects loom huge; straight lines stay straight with no fisheye |
| About 84° | Action in the environment, close-up people | 1–1.5 m | The camera sits close, the environment remains visible around the subject; straight lines at the frame edges stay straight |
| About 47° | Documentary, neutral | 3–5 m | Natural human-eye perspective; differences in shot size come only from camera distance |
| About 29° | Medium-shot portraits | 4–6 m | Shallow depth of field, sharp subject, background opened up |
| About 18° | Emotional close-ups, voyeurism | 6–8 m | Only a thin focal plane remains, the rest dissolves into heavy blur; the background is compressed |
| About 8° | Distant viewing, peeping | 20–25 m | Depth is flattened; a blurred foreground occlusion covers the lower 30–40% of the frame, framing the subject in the distance |

- Content decides the viewpoint: do not cram details into an ultra-wide angle or a crowd into a telephoto.
- One content type per shot: if one shot needs faces, geography, and macro detail at once, split it into inserts.
- A neutral documentary feel is not the default; choose it only when wanted.
- Distant long-lens viewing needs a blurred foreground occlusion.
- Wide-angle viewpoints need a close camera distance to expand the space; otherwise the space will not expand.
- Use one angle convention consistently in a draft (write diagonal angle of view consistently), or delete the degrees and keep only the visible result.
- Rewrite empty or self-contradictory lens words ("wide-angle close-up", "telephoto full shot", bare "extreme long shot" or "establishing shot") as viewpoint + distance + result; "no wide angle" is not an instruction without the desired viewpoint.

For applying a band to camera placement and framing, use the `cinematography` skill.

## 8. Scale

When scale has only one source, the model invents one, and it differs from shot to shot. **Write the scale trio together**: real size, proportion of the frame, and a comparison object.

- Clamp height from both ends: "not one centimeter taller than him; when unsure, draw him shorter rather than taller".
- Four items for non-human scale: absolute size ("thirty meters tall"), part analogy ("the open palm is as wide as a family car"), relative silhouette ("at least five times the height of the person beside him in every frame"), and framing test ("the frame cannot fit his head and feet"). "Huge" alone is useless.
- Indoors, use centimeters plus body parts: "the railing is 110 cm; for a 185 cm person, its top edge falls just above the belt".
- **More than 15 people in frame**: change the approach; make the crowd an asset, add a few foreground extras, write "bodies at the edges of the frame", and do not write a headcount — "hundreds of people" generates five people.
- Write prop counts frame by frame in action; name and exclude extra elements with precise counts ("only two rails, no platform or canopy").
- When neither the scene nor a reference gives a real dimension, use relative comparisons instead of inventing centimeters ("the cup rim reaches just above the table edge", "the box fits inside his palm") and keep the comparison object anchored to the same depth.

For deeper relative scale, perspective, occlusion, and contact rules, use the `spatial-composition` skill when that dimension is in scope.

### Scale with several references

A reference image supplies identity, shape and material only, never size or framing. A portrait close-up character reference makes the person huge; a wide location reference makes its furniture small.

**Read the references first**:

1. Look at every reference image before writing scale. Use images attached in prompt help, or inspect them with `view_reference` when available. Pass `canvas` for local nodes, use 1–8 unbraced semantic addresses per call, and use percentages before timing is known; returned labels give source address, actual frame index/time, and available video facts, with explicit omissions and duplicates referring back. Reuse labelled images already returned in the current context when they are still current; request only missing, stale, or ambiguous frames. Viewing is read-only and separate from binding media to generation. Never guess at unseen contents.
2. Location image: list the fixed-size objects that are actually visible (this window, this bathtub, the door, the table) and where they sit relative to each other and to the floor.
3. Character image: note the framing (face close-up, half body, full body). A close-up or half-body reference never implies the person is that large in the shot; the shot must state shot size and the person's share of frame height.
4. Choose comparison anchors only from objects visible in the location image or named in the script; estimate their size from the real-size table; values in the script or entity descriptions override the table.
5. Write what you derived as positive scene facts in the prompt (shot size, frame share, same-depth comparison). Do not describe the reference images themselves ("in the reference picture...") and do not add objects the image and script do not contain.
6. If no image can be viewed (tool unavailable, item omitted, image missing), say so in the reply and fall back to anchors named in the script; never guess at unseen contents.

Every shot that combines a person with a location or prop reference must state in the prompt body:

1. Shot size and camera distance.
2. The person's share of frame height (for example "standing full body, about half of the frame height").
3. At least one comparison against a fixed-size object of the location, at the same depth, in centimeters plus a body landmark (for example "the window sill is at her hip, the window top about 40 cm above her head"; "the bathtub rim reaches just below his knee, the tub is as long as he is tall").

When the person and the object are at different depths, state both distances from the camera instead of comparing heights directly. Character references: when the person must appear full body, prefer a full-body sheet over a face close-up; the asset rule in [assets.md](formatRules/assets.md) already requires consistent full-body scale.

### Real sizes to anchor against

| Object | Typical size | Body landmark for an adult of about 170 cm |
|---|---|---|
| Adult | Man about 172 cm, woman about 160 cm; head about 1/7.5 of height | — |
| Ceiling | 260–280 cm | — |
| Interior door | 200–210 cm high, 80–90 cm wide | — |
| Window | Sill 80–90 cm, 120–150 cm tall, top near door height | Sill at hip |
| Bathtub | 150–170 cm long, 70–80 cm wide; rim 50–60 cm | Rim at knee to lower thigh |
| Dining table or desk | 72–76 cm | Upper thigh / hip crease |
| Chair seat | 43–46 cm | Knee |
| Sofa | Seat 40–45 cm, back 80–90 cm | — |
| Bed | Top 45–60 cm, 200 cm long | — |
| Kitchen counter | 85–90 cm | Waist |
| Bathroom sink | 80–85 cm | — |
| Railing | 105–110 cm | Above the belt |
| Stair riser | 15–18 cm | — |
| Sedan | 145–150 cm tall, 450–480 cm long | Roof at shoulder |

These are typical values; a user's script or asset description overrides them.

### First frames

**Distinguish the three image jobs.** A **composed opening keyframe** is a generated, inspected still of what frame 0 should look like; it is the right `first-frame` source and the strongest tool for composition and face consistency. Character portraits/canonical looks, location or scene sheets and prop sheets are `reference-image` assets only. The previous clip's tail frame is an ordinary reference by default: it carries scene layout, blocking, wardrobe, lighting and colour continuity, not frame 0. Use a tail frame as `first-frame` only when all three continuous-take conditions hold: same camera setup with no cut (no angle, shot-size or reverse-shot change) and no time jump; every face identifiable anywhere in the new clip is already identifiable (frontal or 3/4, sharp, large enough) in that handover frame; and the frame is sharp with no heavy motion blur, smear, morphing or compression damage. Otherwise keep it as a reference and use a composed opening keyframe if the shot needs a controlled opening. Follow the `long-video-chaining` skill for the full per-clip decision tree, schema-gated exceptions for a new face, and handover wiring.

**Per-clip face inventory.** Before choosing any opening input, list every face that will be identifiable anywhere in this clip. For each, mark whether it is already identifiable in the handover or opening frame (frontal or 3/4, sharp, large enough) or new. A turned-away, occluded, tiny or blurred face counts as new: bind that character's canonical portrait reference, or compose an opening still containing everyone when the face must be in frame from frame 0; do not rely on a tail frame as `first-frame`.

When a shot needs a controlled opening, build a composed opening keyframe with an image model using the location and character references plus the scale wording; inspect the actual result with `view_reference` and regenerate only after fixing the failing dimension, then drive the video from the approved image with the `first-frame` input role. When a new clip opens with a new face from frame 0, include everyone in that still using the canonical portraits plus the tail frame as layout reference. When combining multiple references into an opening frame ready for action, use the `first-frame-composition` skill. Approvals and retry discipline follow `generationAndRevision` (`workflow` reference `references/methods/generationAndRevision.md`); any generation or retry needs explicit compute authorization, and a successful file return is not acceptance.

Acceptance check on the actual generated frame before wiring it as `first-frame`:

1. Each face is the same person as its reference: not swapped between characters, not averaged.
2. Each person is at the stated position, facing, and depth layer; left/right matches the spatial map and adjacent shots.
3. Scale anchors from the prompt hold (for example sill at hip).
4. People and prop counts are right; no extra figures.
5. Light direction matches the location.

Use the `visual-review` skill to inspect actual frames and diagnose only the failing dimension; do not rewrite passing blocks. When composition, scale, and light pass but a face is wrong, do not reroll the whole frame: run an approved image-gen re-anchor pass that keeps the candidate's framing, pose, and light and restores the face from `@{character#image}` as described in the `long-video-chaining` skill (Topology B), changing only the face. Models whose schema forbids mixing first/last frames with reference images need every person already present in that first frame; use the `long-video-chaining` skill for the per-clip first-frame decision tree, schema-gated exceptions and FL2V versus R2V roles, and the `shot-continuity` skill when matching an actual adopted ending or next opening pose. Write the prompt with the "First frames and multi-reference composition" rules in the `image-prompting` skill when reference placement and identity anchors are involved.

## 9. Common failures

Triage visual symptoms by dimension in the `visual-review` skill (identity, camera/optics, action, space/scale, light, performance, continuity) and use the workflow method `generationAndRevision` for the retry ladder, model priors, and stop-loss.

Starting examples: common shot-design failures and fixes:

| Symptom | Cause | Fix |
|---|---|---|
| The shot slides back to a medium shot on its own | Viewpoint not locked | One viewpoint per shot; change only on a hard cut |
| Face bent and deformed | Wrote "ultra-wide / extremely wide" to shoot a face | Choose a band by purpose; write degrees plus distance |
| Faces swapped between two characters, or a face looks like an average of the reference | Bare references expand long descriptions that compete with the images; people not bound to positions | Use `#image` references with a few anchors, bind each person to a position; repair a wrong face with a re-anchor pass (section 8, First frames) |
| Frame becomes empty, people pushed away | Bare "extreme long shot" or "establishing shot" | Write viewpoint, distance, and result together |
| Camera movement averaged and not working | Compound camera move in one shot | Keep only one main axis |
| Space falls apart as soon as the camera moves | A single front reference cannot support volume | Add an angle from the other side; use a 3/4 view for location sheets |
| Characters teleport, switch positions, cross the axis | No unchanging spatial map per scene | Use the same map, pasted verbatim into every shot in the scene |
| After a reverse angle the sofa moves to the same side and the door disappears | Reverse angle did not rewrite camera relationships | Rewrite the viewing relationship for that shot, not the whole set |
| Only "he is on the left" written, foreground and background jump around | Missing items among the seven facts | Complete position, orientation, gaze, and layer |
| The same object is a different size in each shot | Scale has only one source | Use the scale trio |
| Person huge, room furniture tiny (or the reverse) | Size came from each reference's own framing; no shot size, frame share or same-depth comparison written | Write the three items from Scale with several references; use the real-size table; for exact scale composite a first frame |
| A crowd collapses into three or five people | Crowds are treated as countable individuals | Treat the crowd as an asset; write bodies at the edges, not a headcount |
