# Seedance prompt structure

The format of a Seedance video prompt: block order, labels, reference binding, shot markers, lock sentences, capacity and multi-segment joining. This document covers format only, not how each shot's picture is decided.

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, always write `@{...}` semantic references in `<prompt>` (never hand-write `{{ref N}}`); Openflow compiles them to the `{{ref N}}` markers shown in the compiled prompt. For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — read [long-video-chaining](../../../../long-video-chaining/SKILL.md) on demand for clean handover frames and brick-by-brick continuity; it also covers shots beyond 15 seconds and multi-segment long takes. A cut, reverse angle, or intended time skip does not require same-camera handover wiring.

The default Seedance prompt body is written in Chinese. The examples in this document are English equivalents for readability; when the project content language is Chinese, write the full prompt body, labels and fixed sentences in Chinese, and keep the same block order and rules. An existing English template may keep English labels and body text, but one film uses only one kind.

## 1. Writing conventions

| Part | Rule |
|---|---|
| Body language | Chinese for the default Seedance format; an existing English template may keep English. This document shows English equivalents |
| Block labels | Wrapped in 【】 and written in the project content language; the block names below are the English equivalents. Keep one label language throughout. If the project already has an English template, English labels may be kept, but one film uses only one kind |
| Style | Not written. The visual style comes in through reference images (asset images are already produced to the style and fixed); only when this clip has no reference images at all, reference the Library style entity (`@{<style-id>}`) in the first block or add a `【Style】` block when model rules require literal placement, using the style entity description, not counted among the 13 blocks below |
| Wording | Literal visual language only: what the camera can see (shape, proportion, colour, material, texture, light, pose, motion); no metaphors, similes, idioms, chengyu or literary epithets, and a noun appears only when that object belongs in frame. Replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with concrete light, lens, material or framing choices; quoted dialogue is exempt. See the image-prompting literal visual language table |
| Dialogue, lyrics, on-screen text | Keep the original language and text; do not translate |
| Numbers, times, ratios | Write them as they are: `47°`, `0:00–0:03`, `2.39:1` |
| Generation parameters | Resolution and model are set on the platform and do not go into the body |

## 2. Block order (13 blocks)

Write the 13 blocks in order and delete any block that does not apply entirely, leaving no empty heading. The order encodes four layers: first establish identity (who, where, how it is shot), then write optics and body (how it is seen, moves and is lit), then simulation (physics and sound), and finally enforcement (locks and constraints).

| # | Block | What to write | When it may be omitted |
|---|---|---|---|
| 1 | 【Scene background】 | Two sentences: what happens + what this clip must deliver | Never omit |
| 2 | 【Active references】 | Reference summary + per-image responsibilities (see 4) | Omit when there are no references |
| 3 | 【Shooting mode】 | How many shots, at which second the cuts fall, total duration; aspect ratio see below | Never omit |
| 4 | 【Spatial geography】 | The nine map items: camera position, facing, foreground/midground/background, landmarks, character positions, paths, light direction; scale anchors: one same-depth size comparison per character against a fixed object, in cm | May be abbreviated in a single closed space with no blocking |
| 5 | 【Opening state】 | One paragraph per shot: each person's position, facing (which side of frame the face and torso point to; which way a directional object such as a car or door faces), what is in their hands, centre of gravity; the in-position lock "all subjects are in position; no one else enters frame afterwards" | Never omit |
| 6 | 【Optical lens】 | Per shot: viewing angle + camera distance + visible result + lens lock | Omit when there is no lens-language requirement |
| 7 | 【Style】 | Values specific to this clip: colour ratio, texture of this scene; do not restate the style, and do not write what the reference images already carry | Omit when the reference images already cover it |
| 8 | 【Camera movement】 | Movement per shot (one main axis per shot), or "camera fixed" | Never omit |
| 9 | 【Action timeline】 | One paragraph per shot: lock the camera position at the start, 2–5 micro-events with seconds inside, cut points on their own line | Never omit |
| 10 | 【Lighting】 | Eight items: key light source, direction, which side of the light the camera is on, lit and shadowed sides of the subject, background brightness, exposure priority, allowed highlights, light-to-dark ratio | Never omit |
| 11 | 【Physics】 | One behaviour sentence per material: write wet and dry separately; contact points, weight and consequences wait for the next shot | May be omitted for a still-life insert |
| 12 | 【Audio】 | Room tone + sound events with seconds + distance layers + ending | Never omit (write on-location sound even when there is no sound) |
| 13 | 【Positive locks】 | Failure prevention for this clip, 10–20 short sentences separated by `·` | Never omit; see 6 and 7 |

**Whether to write the aspect ratio**: write it into the shooting mode only when you can guarantee this line always matches the platform's output parameters (make it a project constant and change it together with the platform settings); if you cannot guarantee it, delete it — a wrong ratio is worse than none.

## 3. Conditional blocks

Insert as the shot needs; if not needed, do not write:

| Conditional block | When to add it | Where to insert it |
|---|---|---|
| Who is who | Two characters look alike and are easily swapped | Before the opening state |
| Performance task | There are living people in frame: goal / obstacle / tactic / subtext | After the opening state |
| Dialogue | Someone speaks: who, time window, original text, voice block, who stays silent | After the action timeline (or merge the dialogue cue into the action timeline) |
| Facial detail | Eyes, blinks, micro-expressions in a close-up | After the action timeline |
| Composition | Composition has hard requirements (symmetry, foreground occlusion, negative space) | After the optical lens block |
| Material | This clip has material or film texture that needs emphasis | Before physics |
| Continuity | Carries over clothing, injuries or prop states from the previous clip | Before the positive locks |
| One-take lock | A single shot with no cuts | After camera movement |
| Negative | Only when the same symptom repeats across three or more shots | At the very end of the whole prompt |

## 4. Reference binding

- Write `{{ref N}}` for every reference; images, videos and audio **share one numbering scheme**, numbered consecutively in binding order, and each number is used only once. Numbering starts from `{{ref 1}}` in every clip and does not reuse the numbers of the film-wide asset table.
- Summary line: `This segment has {N} references: {{ref 1}} is {visual role, object or place}, {{ref 2}} is {visual role, object or place}.`
- Scope sentence (immediately after the summary line, written once): `Image and video references control only identity, geometry and appearance, not composition, cropping, camera height or angle.`
- Identify a character reference by a stable visual role or appearance description (for example `the woman in the dark gray coat`), never by the character name; character names appear only inside quoted spoken dialogue. On first appearance pair the character reference with one fixed visual anchor phrase for hair, outfit and build, and reuse it verbatim across shots. In XML source a bare character reference compiles to the model marker plus visual description without the name; `#name` is for text prompts and quoted dialogue only.
- Reference images do not carry size either; scale comes from 【Spatial geography】 and 【Optical lens】 ([scale rules](../shotDesign.md#8-scale)).
- Per-image responsibility, one to three sentences, stating what it owns and does not own:
  - Image: `{{ref N}} — {visual role or object} reference: provides only {face / building and material / object structure}; {camera position and action} come from the prompt.`
  - Video: `{{ref N}} — {visual role or object} reference: provides only {action rhythm / camera movement}; everything else comes from the prompt.`
  - Audio: `{{ref N}} — {audio type}: provides only {timbre / beat}; the picture action syncs to it, not the other way round.`
- For video and audio references, state the usage: `copy` (reproduce as is) or `reference` (take only the characteristics); in a Chinese prompt use the standard Chinese terms for these two modes.
- Priority: identity > space and action > optics and light > style. A location reference does not override this shot's camera position, and a style reference does not override identity and light.

## 5. Shot markers, cut points and lens locks

| Element | How to write it |
|---|---|
| Shot number | `Shot 1 —`, `Shot 2 —` |
| Duration and cut points | Absolute seconds: `hard cut at 0.0 s / 3.5 s / 6.5 s` |
| Cut types | Only six: hard cut, impact cut, match cut, insert cut, reverse cut, whip cut |
| Closing statement | `Total duration about {S} s. Shot count {N}. Cut count {M}.` |
| Writing quantities | Positions use frame percentages (`x36% / y64%`) or the rule of thirds; distances use metres; colour temperature uses K |

**Lens lock**: at the start of each shot write `Lens lock: about X° diagonal field of view` and at the end `Lens check: X° held, no drift`, with the same X in both places. A change of viewing angle happens only at a hard cut. **No push, pull or zoom within a shot**: to go wider, only move the camera backwards while keeping the same focal length; a push or pull wanted in shot design is here turned into "hard cut + moving the camera position forward or back", or is split into two generations.

Pick one lock by focal length and paste it verbatim:

| Lock | Sentence |
|---|---|
| Telephoto lock | `The whole shot stays on a telephoto lens: no lens change, no focal drift. For a wider picture, only move the camera backwards and keep the same focal length; every frame keeps the background compressed and softened.` |
| Wide-angle lock | `The whole shot stays wide-angle and no part turns into a telephoto portrait. The environment stays visible around the subject, the camera stays close, and the wide-angle spatial expansion and depth are kept.` |
| Standard lock | `Natural human-eye perspective, plain and neutral, with no wide-angle distortion and no telephoto compression.` |
| Multi-shot lock | `One lens for the whole film, about X° diagonal field of view; the focal length does not change within or between segments.` |

## 6. Identity locks and location locks

Identity locks come in four levels; choose only one per clip and do not stack them:

| Level | Used for | Sentence |
|---|---|---|
| 1 | Single shot, single reference | `Identical to the reference.` |
| 2 | Across shots, same shot size throughout | `Identical to the reference — this face belongs to the reference.` |
| 3 | Across shots with changing shot size (back and forth between medium and close-up) | `Identical to the reference — this face belongs to the reference, at every shot size.` |
| 4 | The camera position must also be locked (reverse shots, one-take), or the reference image's composition is stealing the scene | `Identical to the reference — the reference owns only this face, not the camera position; the camera position is written separately and is not inherited from the reference.` |

Within a sentence or two after a location reference, you must add: `The camera angle is not inherited — the scene image provides only "this place", not the camera.` Without it, every shot looks cropped from the same location photo, with characters always facing the same way.

You may also skip the lock sentence and rely only on the per-image responsibility sentences in section 4 for the same function; choose one of the two and keep it consistent across the film.

## 7. Positive locks and the place of negatives

- Put positive locks at the end of the 13 blocks, 10–20 short sentences, each one a checkable fact: who is on which side, where the light source is, how many objects, how many people in frame.
- Write positive states: "the camera is always on the south side of the line between the two people", not "do not cross the axis".
- Do not open the negative block by default; open it only when the same symptom repeats across three or more shots, place it at the very end of the prompt, separate phrases with `·`, and list only problems that actually occurred in this film.
- Do not paste self-check prohibition lists, analyses or defect logs into the body.

## 8. Capacity (time-limited)

The table below gives starting values for writing and for calculating clip count; if the user or the platform UI gives different numbers, use the new ones.

| Item | Starting value |
|---|---|
| Duration per generation | Seedance 2.0 about 4–15 whole seconds; Seedance 2.5 about 4–30 whole seconds |
| Reference cap | As shown in the platform UI; reference video and audio each have their own duration limits |
| Reference count and mode | 1 image uses image-to-video, 2 use first/last frame, 3 or more use reference-to-video; some platforms can treat 1–2 images as references rather than first/last frames |
| Resolution | 480p / 720p / 1080p; start from the lowest tier per project preference |
| Prompt character cap | As shown in the platform UI; when over, trim by block: delete physics detail and optional conditional blocks first; never delete the opening state, action timeline, lighting or positive locks |
| Aspect ratio | 16:9, 9:16, 1:1, 4:3, 3:4, 21:9, adaptive |
| Audio | Generated in the same pass when the model supports it |

## 9. Multi-segment joining

When the finished film exceeds the per-generation cap, cut it into segments: clip count = ⌈total duration ÷ per-generation cap⌉.

- **By default, write** light direction, geometry and opening state separately for each segment, aligning them through prompts rather than chaining.
- Choose splice points at action pauses or cuts, not in the middle of movement.
- **Tail frame = ordinary reference by default**: bind the previous segment's tail frame as an ordinary `reference-image` for scene layout, blocking, wardrobe, lighting and colour continuity, plus canonical portraits for identity; it is not the next clip's `first-frame` unless the clip is an uninterrupted same-camera continuation (no cut, angle/shot-size change or time jump), every face identifiable anywhere in the next clip is already identifiable in the handover frame, and that frame is sharp with no heavy motion blur, smear, morphing or compression damage. For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — read [long-video-chaining](../../../../long-video-chaining/SKILL.md) on demand for the per-clip decision tree, schema-gated exceptions, clean handover frames, image-gen re-anchoring bridges, FL2V vs R2V physics, and `sequence` vs `first-frame` wiring; it also covers shots beyond 15 seconds and multi-segment long takes. When a new face enters, keep the tail as a reference and plan a cut, occlusion or entrance, or use a composed verified opening still as `first-frame` when the face is on screen from frame 0. Bind an inspected handover frame as `first-frame` only where the active Seedance mode and schema actually provide that role and the user approves; an ordinary reference is not a first-frame binding, does not lock frame 0, and does not guarantee an exact match.
- Character portraits, asset boards and scene sheets are references, not first frames. When a composed opening still is used directly as the first frame, image-to-video often outputs at the source image's ratio and does not guarantee 9:16 or 16:9. To fix the aspect ratio, first extend the canvas to the target ratio and then generate, or switch to first/last-frame mode and state the aspect ratio.

## 10. What does not go into the body

| Content | Where it goes |
|---|---|
| Analysis, goals, platform notes, defect logs, revision notes | Working draft |
| Resolution, model | Platform settings |
| Scene numbers, episode numbers, script header | Working document |
| Self-check list | Do not paste into the finished prompt |

## 11. When the project already has a custom block order

If the project already has its own block names and count (for example a template built up by the user or team), write by the project's block order: **replace all 13 blocks, mixing nothing and mapping nothing across the two**; blocks may be deleted but the order stays. Note at the top of the draft "this project uses its own block order". The general 13 blocks serve only as a completeness check.

## 12. Skeleton example

One clip from a vertical short drama: two shots, 10 seconds. The example demonstrates format only and is not a fixed template; square brackets are content to replace per project.

```text
【Scene background】Late night at the base of the apartment block; the man in the dark coat hands an envelope to the woman in the light coat. This clip must deliver: the woman finds there is not enough money in the envelope.

【Active references】This segment has 3 references: {{ref 1}} the man in the dark coat, {{ref 2}} the woman in the light coat, {{ref 3}} the base of the apartment block. Image and video references control only identity, geometry and appearance, not composition, cropping, camera height or angle.
{{ref 1}} — the man in the dark coat reference: provides only the face, hairstyle, build and clothing; camera position and action come from the prompt.
{{ref 2}} — the woman in the light coat reference: provides only the face, hairstyle, build and clothing; camera position and action come from the prompt.
{{ref 3}} — Base of the apartment block reference: provides only the positions of the building, ground and streetlight; the camera angle is not inherited — the scene image provides only "this place", not the camera.

【Shooting mode】2 shots. Starts at 0.0 s, hard cut at 5.0 s, total length 10 s.

【Spatial geography】Directions are relative to the frame. The apartment door is on the right side of the frame, with a streetlight beside it. The man stands under the streetlight with his back to the door; the woman is directly opposite him, 1 meter away. The camera is on the south side of the line between them and stays on that side. The streetlight is behind the man's right shoulder, and the shadow falls toward the front left of the frame. The streetlight pole is about 4 m tall, more than twice the man's height; the apartment door top is about 30 cm above his head.

【Opening state】Shot 1: The man is in the right third of the frame, torso facing the woman, right hand holding the envelope up at chest height; the woman is in the left third, both hands in her coat pockets, eyes on the envelope. Shot 2: the woman is slightly left of the center of the frame, both hands holding the opened envelope, looking down at the flap. All subjects are in position; no one else enters frame afterwards.

【Optical lens】Shot 1: Lens lock: about 47° diagonal field of view, camera 4 meters from the two people, both in full body, natural human-eye perspective. Lens check: 47° held, no drift. Shot 2: Lens lock: about 29° diagonal field of view, camera 5 meters from the woman, chest-up, the streetlight in the background softened. Lens check: 29° held, no drift.

【Style】Color ratio for this clip: 60% warm orange sodium light, 30% deep blue night, 10% the white of the envelope.

【Camera movement】Shot 1: camera stays in place, with a slight handheld tremor in the image. Shot 2: camera fixed.

【Action timeline】
Shot 1 — (0.0–5.0 s) Camera position and composition locked. 0.5 s the man extends the envelope forward; 1.5 s the woman pulls her right hand out and takes it, fingertips pinching one corner of the envelope; 2.8 s the woman uses her thumb to flick open the flap and looks inside; 3.6 s the man puts his hand back in his pocket and shifts his gaze to the apartment door; 4.5 s the woman's hand stops.
Hard cut at 5.0 s, on the frame where the woman's hand has stopped and she has not yet looked up.
Shot 2 — (5.0–10.0 s) Camera position and composition locked. 5.5 s the woman's thumb counts along the edge of the banknotes; 6.0 s the woman looks up toward the man off-screen right; 7.5 s She folds the envelope back and presses the crease with her fingers; 9.0 s Her gaze returns to the envelope.

【Dialogue】The woman (6.2–7.2 s, slightly left of the center of the frame): "Is this all?" The man is off-screen, lips closed and silent.

【Lighting】Key light: a sodium streetlight above and behind the man's right shoulder, about 2000K. Direction: rakes in from the upper right rear of the frame, shadows toward the front left. The camera is on the dark side. Lit and shadowed sides of the subjects: the right sides of both faces are lit, the left sides sink into shadow. Background: the apartment building wall is darkened to a silhouette. Exposure priority: expose for the bright area under the streetlight, allowing the shadowed side of the face to fall into deep shadow. Light-to-dark ratio about 4:1. Allowed highlights: the edge of the envelope, a point of light in the woman's eye, and the metal edge of the electric scooter handlebar.

【Physics】The envelope paper is soft; the pinched corner bends slightly and slowly springs back when released. The coat is dry heavy cotton; when she raises her arm, the cuff folds bunch at the elbow. When the thumb flicks the edge of the banknotes, they lift slightly and fall back.

【Audio】Room tone: low-frequency traffic from the distant road, a faint hum from the streetlight current. 1.2 s Envelope paper friction; 2.9 s The soft sound of the flap being flicked open; 6.2 s Dialogue; 8.5 s A car horn in the distance. Distance: distant traffic, fabric at mid distance, breathing close to the body. Everything except the written dialogue is on-location sync sound; music added in post.

【Positive locks】The man always on the right side of the frame, the woman always on the left · Camera always on the south side of the line between them · Streetlight always above and behind the man's right shoulder · There is only one envelope · There are only two people in the frame · The man's lips stay closed while the woman speaks · Both shots share the same night and the same light direction.

Total duration about 10 s. Shot count 2. Cut count 1.
```

## 13. Pre-handover self-check

Check item by item before handing over each prompt. Report the results in the reply, one item per line, with the basis for each (for example "reference numbering: 1–3 consecutive in this clip, summary line consistent with the body"); write "not checked" when unsure, do not write a vague "all passed", and do not merge it into one paragraph; do not paste it into the prompt body. Write one "opening | first beat" line per shot, for example:

```
Shot 1 | Opening: he sits astride the bike, face toward frame left, phone against his right ear | First beat 0.6 s: the phone comes down from his ear
Shot 2 | Opening: the phone already rests on his left thigh | First beat 4.5 s: he looks up toward frame right (the phone no longer moves)
```

- [ ] The complete prompt text is saved: in the generation node XML under `canvases/<canvas>/nodes/`, or in a working-draft file in the project directory; not only in the conversation
- [ ] When one file holds several clips, each is a complete text that can be used on its own: do not write "same as the previous clip", "same responsibilities" or "same place as the previous clip"
- [ ] There is no 【Style】 block and the body does not restate the style (the reference images already carry it); add a 【Style】 block only when this clip has no reference images at all, and its text must match the Library style entity's approved description (read the entity this turn before comparing)
- [ ] The body has no negative main clauses; the negative block opens only when the same symptom repeats across three or more shots
- [ ] Write one "opening | first beat" comparison line per shot: the opening is the state before the action starts, and the first beat is the first change starting from that state; an action already completed in the opening (the phone already resting on the leg) is not performed again in the timeline
- [ ] Dialogue matches the script character for character, covering exactly the dialogue this clip should cover, no more and no less; do not add dialogue that is not in the script
- [ ] The time window for each line is enough to say it: characters ÷ seconds in the window is no more than 5 (35 characters need at least 7 seconds); calculate it line by line and write it into the self-check, and when over, split the line, split the shot or lengthen it
- [ ] Frame positions (left, right, centre) and facings (which way the face, torso or vehicle front points) written in the positive locks, dialogue lines and action timeline agree with each other; a state written as "always" in the locks does not change in the timeline; after "no one else enters frame afterwards" no person or vehicle enters; an action in the timeline (standing up, taking the phone down) has a source in the opening state or the previous beat
- [ ] Perform only the action within this clip's storyboard range: what the previous clip already finished is not done again, and the next clip's action is not brought forward
- [ ] Check once by which side the camera is on: a person facing away from the camera has no visible face, so do not write light or expression on their face; people and animals present in the previous clip are either in frame here or their whereabouts are stated; the same object cannot be both "not touched" and pressed or pushed; one hand holds one thing at a time
- [ ] 【Opening state】 has one paragraph per shot, and the number of paragraphs equals the number of shots in the action timeline
- [ ] Only one person speaks in a shot; for a two-person conversation, split the shots, or write the dialogue cues in order and state that the silent person's lips are closed
- [ ] Reference numbering in this clip runs consecutively from 1 with no gaps, and the numbering in the summary line, responsibility sentences and body agrees; a reference whose image does not exist yet is written in the summary line as "`{{ref N}}` to be supplied: {visual role or object}" and is not treated as already bound
- [ ] The shot seconds add up to this clip's duration; the duration is a whole number of seconds and falls within the chosen model's per-generation range
- [ ] Every shot in this clip that shows a person together with a location or prop reference states shot size, the person's share of frame height and a same-depth size comparison with a fixed object (shotDesign scale rules)
