# MiniMax H3 prompt structure

Format and limits of MiniMax H3 video prompts. H3 reads the prompt as one timeline in order and generates picture and audio in the same pass. What to settle before writing is in skill `video-prompting`; shot craft belongs to `shot-craft`, continuity to `continuity`, and general wording to `references/methods/promptWriting.md`. For shots over 15 seconds, multi-segment chaining, handover wiring and the quality-tier option, follow skill `long-video-chaining` on demand; a cut, reverse angle, or intended time skip needs no same-camera handover wiring.

**Write every key in English, whatever the project language.** H3 expects structured English. MiniMax's hosted service can turn free text into it; a self-hosted or third-party H3 has no such step. Only dialogue and lyrics inside `<d>` and text visible in the picture keep their original language. Copy key names, tags, shot markers, vocabulary, and fixed sentences exactly.

**References and hand-typed tags.** Write every bound image, video, or audio reference as `@{...}`; Openflow compiles it to `<Picture N>` / `<Video N>` / `<Audio N>`. For a person use `@{<id>#image}` with an English anchor phrase, because a bare reference pastes the Library description in the Library's language. Type these tags yourself: `<Subject N>`, `<d>`, `<scenetrans>`, `<cutoff>`, and the `<Picture N>` of a frame input (section 8), because an image bound as `first-frame` or `last-frame` has no inline reference and an extra `@{...}` would bind another image. In a node XML file escape `<` as `&lt;`; `propose_prompt` takes the plain characters.

Write literal visual language only; see skill `image-prompting` section "Literal visual language". Quoted dialogue and H3's own style words (`Cinematic`, `live-action`, `2D-animated`, `3D CG`, `claymation`, `watercolor`, `vintage film`) are exempt.

## 1. When to choose H3

| Need | Choose |
|---|---|
| Audio and picture in one pass, lip sync, multilingual dialogue | H3 |
| Retention stated per reference (fully preserved / partially preserved / attribute transfer) | H3 six keys |
| One generation over 15 seconds, or more references than H3 takes | Seedance |
| Spatial geography, lighting contract, per-material physics, group locks written block by block | Seedance |

One film may mix models; each node follows the format of its own model. Converting a prompt loses detail, so say what is lost first. H3 to Seedance loses the retention words (write "provides only X, the rest is given by the prompt" per image) and the speaker binding with its ending action and closed lips (put them in the dialogue block). Seedance to H3 loses positive locks, per-material physics, the lighting contract, and spatial geography (compress them into prose) and the six cut types.

## 2. Capacity

Current limits; when the active model schema or Inspector UI gives different numbers, those win.

| Item | Current value |
|---|---|
| Duration | Whole seconds 4–15 |
| Resolution | 480P to 2K depending on the model variant; 24fps |
| Audio | Generated with the picture; dialogue in Chinese, English, French, German, Italian, Japanese, Korean, Portuguese, Russian, Spanish, and Arabic |
| Aspect ratio | 21:9, 16:9, 4:3, 1:1, 3:4, 9:16, adaptive; text-only video needs a concrete ratio, and a frame input sets the ratio itself |
| Reference limit | 9 images / 3 videos / 3 audio, 12 files in total; videos and audio 2–15 s each and 15 s in total per kind; audio cannot be the only reference |
| Input modes | Frame inputs (`first-frame`, `last-frame`) or reference inputs, never both on one node; section 5 shows how a reference image can still steer the ending |
| Prompt limit | 7,000 characters on MiniMax's API; another host may reject anything over 4,000, so aim for 3,500 when its limit is unknown |
| Parameter surface | No seed, negative prompt, or guidance; node parameters do not go into the body |

## 3. Key structure

Reference inputs bound: six keys. No references, or only a first or last frame: three keys. Keep every key, in this order.

**Three keys:**

```
integrated_multimodal_description: [Shot 1] {style word, shot size, opening pose}. {action, camera, speech and synchronized sound in playback order}. {ending pose, held through the end of the video}.

overall_soundscape: {ambient sound, action sounds, non-verbal human voice}

non_diegetic_music: {instruments, tempo, dynamic changes; or N/A}
```

**Six keys**, as a complete source example:

```
subject_definitions:
<Subject 1> is the woman in @{linxiao#image}, with a black low ponytail and a grey wool coat.
<Subject 2> is the man in @{zhou#image}, with short black hair and a navy sweater.
<Subject 3> is the railway platform in @{platform#image}, with steel pillars and one wooden bench.

summary:
[reference generation] <Subject 1> sits beside <Subject 2> on the bench of <Subject 3>, leans her head on his shoulder and speaks one line. One shot that ends on the held pose.

retention_analysis:
<Subject 1> (appears in [Shot 1]): fully_preserved - face, black low ponytail and grey wool coat.
<Subject 2> (appears in [Shot 1]): fully_preserved - face, short black hair and navy sweater.
<Subject 3> (appears in [Shot 1]): fully_preserved - steel pillars and wooden bench; the camera position comes from the description.

detailed_description:
Live-action, cinematic, overcast daylight, muted greys and navy.
[Shot 1] A frontal medium two-shot at seated eye height frames the wooden bench of <Subject 3>. <Subject 1>, the woman in the grey wool coat, sits at frame left, torso and face toward the camera, both hands around a paper cup on her lap. <Subject 2>, the man in the navy sweater, sits right beside her at frame right, torso and face toward the camera, hands on his knees, their shoulders touching. The camera holds a static shot. <Subject 2> raises the arm nearer to her, lays it across her upper back and rests his hand on her far upper arm. <Subject 1> tilts her head sideways until her temple rests on his shoulder; her torso keeps facing the camera. <Subject 1> (S1) says in a low, tired voice, <d>[Chinese] 末班车走了。</d> Her lips close and she lowers her eyes to the cup; his lips stay closed throughout. Both hold still, her temple on his shoulder, his arm across her back, both torsos toward the camera, as the camera holds on this pose through the end of the video.

overall_soundscape:
Light rain on the platform roof and a low station hum continue throughout, with a soft rustle of wool as he moves his arm.

non_diegetic_music:
N/A
```

- The description carries the picture: composition, who is where, light, action, camera, and sound for each shot, each fact once. Keep it to about 280 English words, which puts the whole prompt near 3,500 characters; 350–500 words only when the host is known to take 7,000. When it runs longer, cut repeated appearance, background, and light first, never the opening, the touch, or the ending.
- The first shot opens with the style word that matches the project's approved art style (`Live-action`, `2D-animated`, ...) and the opening pose. The last shot closes with the final pose held "through the end of the video", because an unstated ending leaves H3 free to keep the people moving.
- `summary` is one short paragraph; `subject_definitions` and `retention_analysis` take one line per reference with the two or three features that identify it. More picture description there turns the body into a manual and eats the character budget.
- `overall_soundscape` is 1–4 sentences, `N/A` only for a completely silent video. `non_diegetic_music` is 1–3 sentences, `N/A` when there is no score. Neither repeats dialogue.

## 4. Shot markers

| Position | Writing |
|---|---|
| First shot | `[Shot 1]`, without a timestamp |
| Every following shot | `[Shot 2] At 00:03.500, the camera cuts to ...` |
| Timestamp | Strictly increasing, not exceeding the total duration |
| Inside a shot | Playback order in words (`then`, `as he stops`, `once her hand opens`); a time there reads as another cut |

Missing or non-increasing timestamps will cut it into a slideshow. A cut shows something new; for a slightly different distance or angle, move the camera instead.

## 5. Inline tags

| Tag | Semantics |
|---|---|
| `<Subject N>` | Reusable visible content taken from references: person, place, clothing, prop, style, action, effect |
| `<Picture N>` | An image used as a concrete frame (first, key, last) or as a shot plan |
| `<Video N>` | A source video being edited or continued, or one that provides camera movement, cuts, or rhythm |
| `<Audio N>` | Audio that is copied, or referenced for timbre, music, or beat |

- An image that only defines a person, place, or outfit is cited inside its `<Subject N>` line and gets no line of its own. One subject may draw on several files.
- **A reference image can be named as a frame.** This steers an opening or ending pose while the character references stay bound, which frame inputs cannot do. Reference the checked still and write in `subject_definitions` `@{end-still} is the last frame of [Shot 1], showing the hug from behind.`, in `summary` the task type `keyframe completion`, in `retention_analysis` `@{end-still} ([Shot 1] last frame): fully_preserved - pose and framing.`, and in the shot `the shot ends on @{end-still}`. For other frames write `the shot begins from ...` or `the shot's keyframe corresponds to ...`. Keep the definition and the retention line that short. Only the shot spells the pose out, without the light and background the picture already shows, because telling it three times pushes the prompt past 4,000 characters. It guides the frame rather than locking it, so inspect the result.
- A character `<Subject N>` preserves identity and body proportions; its size in frame comes from the description, and a location subject keeps its real dimensions. Add one scale comparison per shot (`references/methods/shotDesign.md` section 8) next to shot size and camera position.
- Write a person as the tag plus one fixed English anchor phrase (hair, outfit, build), the same words in every shot, never a character name outside `<d>`. See `references/methods/promptWriting.md` and `protocol/mentions`.

## 6. Dialogue and lip sync

| Form | Writing |
|---|---|
| Single-person dialogue | `The young woman with a quiet, breathy voice (S1) says: <d>[Chinese] {verbatim}</d>`; with six keys `<Subject 1> (S1) says, <d>...</d>` |
| Multiple people speaking together | `The two children (S1,S2) shout together, <d>[English] {verbatim}</d>` |
| Voice-over | `The man (S1) says in an off-screen voiceover: <d>[English] {verbatim}</d> while his lips remain completely closed.` |
| Continued across a cut | `<scenetrans>` at the joint in both shots, plus `continues seamlessly across the cut` |
| Cut off by the end of the video | `<cutoff>` |
| No dialogue | Explicitly write "no lines, lips closed throughout" |
| On-screen text | English double quotes, verbatim: `a red neon sign reading "营业中"` |

Number speakers in speaking order `(S1)`, `(S2)`, and reuse the same number for the same person in later shots; people who never speak get no number. Write identity, tone, and action outside the tag.

1. At most one line per shot inside `<d>`; split long lines into shots—long lines are the number one cause of lip drift.
2. Follow each line with an ending action (turn the head, set down the cup, lower the eyes) and write that the lips close; otherwise the mouth keeps moving after speaking.
3. Lines must go into `<d>`; if they are not, the voice becomes voice-over and the mouth does not move.
4. Voice tone, timbre consistency, shot size for dialogue shots, and audio-reference preparation follow `references/methods/sound.md` and `shot-craft`.

## 7. Fixed vocabulary

**Task types**, in square brackets at the start of `summary`, joined with ` + `: `keyframe completion` / `reference generation` / `video editing` / `video continuation` / `audio reuse` / `audio reference`. A video that only lends camera movement or rhythm is `reference generation`.

**Retention words** (for retention_analysis):

- Visual: `fully_preserved` (list the specific unchanged features) / `partially_preserved` (state which part changed) / `attribute_transfer` (moved to a different subject) / `weak_reference` (same category only)
- Audio: `fully_copy` / `partially_copy` / `reference` / `weak_reference`

**Camera movement**: Zoom In / Zoom Out, Push In / Pull Out, Truck Left / Truck Right, Pedestal Up / Pedestal Down, Pan Left / Pan Right, Tilt Up / Tilt Down, Arc Shot, Tracking Shot, POV, Roll Clockwise / Roll Counterclockwise, Shake Slightly / Shake Strongly, Static Shot. Write it as a sentence with amplitude (`with small amplitude` / `with large amplitude`) and speed (`at slow speed` / `at fast speed`), leaving medium out: `The camera pushes in with small amplitude at slow speed toward the letter in her hands.` To lock the frame write `The camera holds a static shot`.

## 8. Fixed sentences

**Frame lines.** With a frame input the prompt's very first characters are the matching sentence, word for word, followed by one empty line and then the keys. `N` is the number of the final shot and `S.SS` the exact duration with two decimals. A node without a frame input has no such line.

- First frame: `For the target video, at 0.00 seconds into the target video, <Picture 1> (from [Shot 1]) is fully referenced.`
- First and last frame: `How the reference pictures align with the target video — Picture 1 (from Shot 1) aligns with the 0.00-second mark of the target video; Picture 2 (from Shot N) aligns with the S.SS-second mark of the target video.`
- Last frame only: `How the reference pictures align with the target video — <Picture 1> (from [Shot N]) aligns with the S.SS-second mark of the target video.`

How the body then works:

- First frame: the body starts from what the picture shows, `[Shot 1] Live-action, cinematic, the woman shown in <Picture 1> stands ..., preserving her appearance, clothing, position, and the layout of the platform`, then the action and the held ending.
- First and last frame: prefer one shot. Write the path between the two pictures instead of describing both again, and land with `settles into the pose, spacing, and composition established by Picture 2 at the end of the shot`.
- Last frame only: start from a plausible earlier state and converge on the picture.

**Action transfer** (six keys): define the movement as its own subject, `<Subject 2> is the turning motion performed in @{<video-node>}.`, and write in `retention_analysis` `<Subject 2> (appears in [Shot 1]): attribute_transfer - its movement, rhythm and blocking move to <Subject 1>; the source picture is not copied.`

## 9. Negation and the capability boundary of references

**There is no negative prompt.** Write what is visible, and keep a short negation at the end of the description only for what a positive sentence cannot exclude: a character or group that should not appear, or an object that a line only mentions (when the line says "I remember that gun", the picture should not show a gun). For precise wording, follow `references/methods/promptWriting.md`.

**Action transfer follows the meaning of a movement, not a skeleton.** Write each action's who, amplitude, speed, and end state per `shot-craft`, add a keyframe reference for rotation or complex camera movement, and give each character a separate action sentence. `fully_preserved` on the source video copies its entire picture.

**Write the camera position as a spatial relationship** (where the camera is, which way it films, which way the subject faces, what the background is); see `references/methods/shotDesign.md` and `shot-craft` for camera placement, reverse-shot pairing, and background anchors.

## 10. How to trace failures

Failure triage and repair order belong to `references/methods/generationAndRevision.md`; generated-media inspection belongs to `visual-review`.

## 11. Pre-handoff self-check

Check every item before handing off each prompt. Report the result in the reply, one item per line with its basis (for example "frame line: first line, 8.00 matches the duration"); write "unchecked" when unsure, never a vague "all passed", and never paste the self-check into the prompt body. General delivery, dialogue-timing, continuity, and scale checks belong to skill `video-prompting`, `references/methods/sound.md`, `continuity`, and `references/methods/shotDesign.md`.

- [ ] Six keys with reference inputs, otherwise three; fixed order, key names verbatim, no unused `<Video N>` / `<Audio N>` lines
- [ ] Every key is in English; only `<d>` content and quoted on-screen text use another language
- [ ] With a frame input, the first line is the frame line word for word, followed by an empty line, with the right final shot number and duration; without one there is no such line
- [ ] The first shot states style, shot size, and every person's position, facing, and hands; the last shot ends on a pose held through the end of the video
- [ ] The touch that makes a pose names who is in front or behind, which way both face, which surfaces touch, and where the arms go; hands that change nothing are left out
- [ ] Shot markers are `[Shot 1]` without a timestamp, then `[Shot N] At MM:SS.mmm`, strictly increasing and within the duration; no other times in the description
- [ ] Dialogue uses `(S1)` and `<d>[language] ...</d>`, at most one line per shot, followed by an ending action and closed lips; silent people have closed lips
- [ ] `non_diegetic_music` is `N/A` or names instruments; negations appear only at the end of the description
- [ ] Every bound reference is an `@{...}` and only the tags listed at the top are typed by hand; in a node XML file every `<` is `&lt;`; definitions match the body; a reference without an image is written as "to be added: {visual role or object}" and is not treated as bound
- [ ] Duration and reference counts are within section 2, and the description is about 280 words by estimate; frame inputs and reference inputs are not mixed on one node
