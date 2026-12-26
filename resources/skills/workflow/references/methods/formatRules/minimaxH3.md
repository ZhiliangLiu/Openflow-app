# MiniMax H3 prompt structure

H3 reads the prompt as one timeline and generates picture and audio together. Settle the shot first with skill `video-prompting`.

**Fixed syntax in English, prose in the language skill `video-prompting` chooses.** Fixed in every language, copied exactly: key names, `N/A`, frame lines (section 6), `[Shot 2] At 00:03.500, the camera cuts to`, `<Subject N>`, `<Picture N>`, `(S1)`, `<d>[Chinese] ...</d>`, style words, and the camera names, task types and retention words of section 4. Dialogue and lyrics inside `<d>` and visible text in quotation marks keep their original wording. H3 reads English and a self-hosted H3 has no rewrite of its own, so non-English prose relies on Openflow's send-time translation. The examples here are in English; Chinese prose looks like this:

`[Shot 1] Live-action，阴天自然光，正面中景，镜头 Static Shot。<Subject 1>，穿灰色羊毛大衣的女人，坐在画面左侧，双手捧着纸杯。<Subject 1> (S1) 用疲惫的低声说，<d>[Chinese] 末班车走了。</d> 她合上嘴唇，保持这个姿势直到视频结束。`

**References and hand-typed tags.** Write every bound image, video, or audio reference as `@{...}`; Openflow compiles it to `<Picture N>` / `<Video N>` / `<Audio N>`. For a person use `@{<id>#image}`, because a bare reference also pastes the Library text. Type only `<Subject N>`, the dialogue tags, and the `<Picture N>` of a frame input (section 6) yourself; a frame input has no inline reference, and an extra `@{...}` would bind another image. In a node XML file escape `<` as `&lt;`; `propose_prompt` takes the plain characters.

## 1. Keys

Reference inputs bound: six keys. No references, or only frame inputs: three keys. Keep every key, in this order.

```
integrated_multimodal_description: [Shot 1] {style word, shot size, opening pose}. {action, camera, speech and synchronized sound in playback order}. {ending pose, held through the end of the video}.

overall_soundscape: {ambient sound, action sounds, non-verbal human voice}

non_diegetic_music: {instruments, tempo, dynamic changes; or N/A}
```

Six keys, one line per reference:

```
subject_definitions:
<Subject 1> is the woman in @{linxiao#image}, with a black low ponytail and a grey wool coat.
<Subject 2> is the man in @{zhou#image}, with short black hair and a navy sweater.
<Subject 3> is the railway platform in @{platform#image}, with steel pillars and one wooden bench.

summary:
[reference generation] <Subject 1> leans her head on the shoulder of <Subject 2> on the bench of <Subject 3> and speaks one line.

retention_analysis:
<Subject 1> (appears in [Shot 1]): fully_preserved - face, black low ponytail and grey wool coat.
<Subject 2> (appears in [Shot 1]): fully_preserved - face, short black hair and navy sweater.
<Subject 3> (appears in [Shot 1]): fully_preserved - steel pillars and wooden bench.

detailed_description:
[Shot 1] Live-action, overcast daylight, a frontal medium two-shot. <Subject 1>, the woman in the grey wool coat, sits at frame left, both hands around a paper cup. <Subject 2>, the man in the navy sweater, sits right beside her at frame right, their shoulders touching, both torsos toward the camera. The camera holds a static shot. She tilts her head until her temple rests on his shoulder. <Subject 1> (S1) says in a low, tired voice, <d>[Chinese] 末班车走了。</d> Her lips close and she lowers her eyes to the cup; his lips stay closed throughout. Both hold this pose, her temple on his shoulder, through the end of the video.

overall_soundscape:
Light rain on the platform roof and a low station hum.

non_diegetic_music:
N/A
```

- The description carries composition, positions, light, action, camera, and sound, each fact once, in about 280 English words or 450 Chinese characters, which keeps the prompt sent to H3 near 3,500 characters. If longer, cut repeated appearance, background, and light, never the opening, the touch, or the ending.
- The first shot opens with the style word of the approved art style (`Live-action`, `2D-animated`, `3D CG`) and the opening pose. The last shot closes on a pose held "through the end of the video", because H3 otherwise keeps people moving.
- Name a person by the tag plus one anchor phrase (hair, outfit, build), the same words in every shot, never a character name outside `<d>`.
- Write literal visual language only (skill `video-prompting`). Quoted dialogue and H3's own style words (`Cinematic`, `Live-action`, `2D-animated`, `3D CG`, `claymation`, `watercolor`, `vintage film`) are exempt.
- `overall_soundscape` is `N/A` only for a completely silent video. Neither sound key repeats dialogue.
- There is no negative prompt. Write what is visible; a short negation goes at the end of the description, only for what a positive sentence cannot exclude.

## 2. Shot markers

`[Shot 1]` has no timestamp. Every following shot is `[Shot 2] At 00:03.500, the camera cuts to ...`, strictly increasing and within the duration. Inside a shot write playback order in words (`then`, `as he stops`), because a time there reads as another cut.

## 3. Dialogue

| Form | Writing |
|---|---|
| One speaker | `<Subject 1> (S1) says, <d>[Chinese] {verbatim}</d>`; with three keys the anchor phrase replaces the tag |
| Voice-over | `The man (S1) says in an off-screen voiceover: <d>[English] {verbatim}</d> while his lips remain completely closed.` |
| No dialogue | `no lines, lips closed throughout` |
| On-screen text | `a red neon sign reading "营业中"` |

- Number speakers in speaking order and keep the number; silent people get none. Tone and action stay outside the tag. Speech outside `<d>` becomes voice-over and the mouth does not move.
- One line per shot, because long lines cause lip drift. After it write an ending action and closing lips, or the mouth keeps moving.

## 4. Fixed vocabulary

**Camera**: Zoom In / Out, Push In / Pull Out, Truck Left / Right, Pedestal Up / Down, Pan Left / Right, Tilt Up / Down, Arc Shot, Tracking Shot, POV, Roll Clockwise / Counterclockwise, Shake Slightly / Strongly, Static Shot. Write a sentence with amplitude (`small` or `large`) and speed (`slow` or `fast`), and leave a medium value out: `The camera pushes in with small amplitude at slow speed toward the letter.`

**Task types**, at the start of `summary`, joined with ` + `: `keyframe completion` / `reference generation` / `video editing` / `video continuation` / `audio reuse` / `audio reference`.

**Retention**: visual `fully_preserved` / `partially_preserved` (state what changed) / `attribute_transfer` / `weak_reference`; audio `fully_copy` / `partially_copy` / `reference` / `weak_reference`.

## 5. A reference image named as a frame

Frame inputs and reference inputs never share a node: a bound first or last frame excludes every reference image, video and audio, including an `@{...}` written in the prompt. Do not remove references to make room for a frame without the user's agreement. To steer an opening or ending pose while character references stay bound, reference the checked still and write:

- `subject_definitions`: `@{end-still} is the last frame of [Shot 1], showing the hug from behind.`
- `summary`: task type `keyframe completion`
- `retention_analysis`: `@{end-still} ([Shot 1] last frame): fully_preserved - pose and framing.`
- the shot: `the shot ends on @{end-still}`, or `the shot begins from ...`

Spell the pose out only in the shot. The still is an ordinary `reference-image`: it guides the frame without locking it, so never promise a seamless join from it, and inspect the result. Identity and audio references stay bound next to it.

## 6. Frame lines

With a frame input the prompt starts with the matching sentence, word for word, then one empty line, then the keys. `N` is the final shot, `S.SS` the exact duration.

- First frame: `For the target video, at 0.00 seconds into the target video, <Picture 1> (from [Shot 1]) is fully referenced.`
- First and last frame: `How the reference pictures align with the target video — Picture 1 (from Shot 1) aligns with the 0.00-second mark of the target video; Picture 2 (from Shot N) aligns with the S.SS-second mark of the target video.`
- Last frame only: `How the reference pictures align with the target video — <Picture 1> (from [Shot N]) aligns with the S.SS-second mark of the target video.`

After a first frame the body opens with one anchor, `[Shot 1] Live-action, the woman shown in <Picture 1> stands ..., preserving her appearance, position, and the layout`, then only motion, camera, sound, and the ending. With both frames prefer one shot: write the path and land with `settles into the pose, spacing, and composition established by Picture 2 at the end of the shot`. With a last frame only, converge on it from a plausible earlier state.

## 7. From the storyboard row

| Column | In the prompt |
|---|---|
| 镜号, 画面任务 | Not written |
| 片段/生成方式 | Rows with one node ID become `[Shot 1]`, `[Shot 2]` ... of one prompt; 文生 means three keys, 首帧 or 首尾帧 three keys and a frame line, 参考图 or 参考视频 six keys |
| 时长 | Cut times; the sum is the node duration |
| 接上一镜 | Inside a clip, the next shot marker; between clips, the opening |
| 镜头 | Shot size and angle, then one camera sentence |
| 开始状态, 画面与动作, 结束状态 | Opening pose, action in order, held ending |
| 台词/声音 | `<d>` line; ambience in `overall_soundscape`; score in `non_diegetic_music` |
| 关联资产 | One definition and one retention line each |

<!-- openflow:prompt-help-cutoff -->

## 8. Capacity

Current limits; when the active model schema or Inspector UI gives different numbers, those win.

| Item | Current value |
|---|---|
| Duration | Whole seconds 4–15 |
| Resolution | 480P to 2K depending on the model variant; 24fps |
| Dialogue languages | Chinese, English, French, German, Italian, Japanese, Korean, Portuguese, Russian, Spanish, and Arabic |
| Aspect ratio | 21:9, 16:9, 4:3, 1:1, 3:4, 9:16, adaptive; text-only video needs a concrete ratio, and a frame input sets the ratio itself |
| Reference limit | 9 images / 3 videos / 3 audio, 12 files in total; videos and audio 2–15 s each and 15 s in total per kind; audio cannot be the only reference |
| Prompt limit | 7,000 characters on MiniMax's API; another host may reject anything over 4,000. Use 350–500 English words or 560–800 Chinese characters only when the host is known to take 7,000 |
| Parameter surface | MiniMax's own API takes no seed or guidance. A self-hosted endpoint, such as one on Colab, may list `seed` in its schema; set it as a node parameter only when the schema has it. Node parameters do not go into the body |

For shots over 15 seconds, multi-segment chaining, handover wiring, and the quality tier, follow skill `long-video-chaining`; a cut, reverse angle, or intended time skip needs no same-camera handover wiring.

## 9. When to choose H3

| Need | Choose |
|---|---|
| Audio and picture in one pass, lip sync, multilingual dialogue | H3 |
| Retention stated per reference | H3 six keys |
| One generation over 15 seconds, or more references than H3 takes | Seedance |
| Spatial geography, lighting contract, per-material physics, group locks written block by block | Seedance |

Converting a prompt loses detail, so say what is lost first. H3 to Seedance loses the retention words (write "provides only X, the rest is given by the prompt" per image) and the speaker binding with its ending action and closed lips (put them in the dialogue block). Seedance to H3 loses positive locks, per-material physics, the lighting contract, and spatial geography (compress them into prose) and the six cut types.

## 10. Reference boundaries and special dialogue

- `<Subject N>` is reusable visible content: person, place, clothing, prop, style, action, or effect. `<Picture N>` is an image used as a concrete frame or shot plan, `<Video N>` a source being edited or continued or one that lends movement or rhythm, `<Audio N>` audio that is copied or referenced for timbre, music, or beat. An image that only defines a subject is cited inside that line and gets no line of its own.
- A character subject preserves identity and body proportions; its size in frame comes from the description, and a location subject keeps its real dimensions. Add one scale comparison per shot (`references/methods/shotDesign.md` section 8).
- **Action transfer** (six keys): define the movement as its own subject, `<Subject 2> is the turning motion performed in @{<video-node>}.`, and write in `retention_analysis` `<Subject 2> (appears in [Shot 1]): attribute_transfer - its movement, rhythm and blocking move to <Subject 1>; the source picture is not copied.` It follows the meaning of a movement, not a skeleton, so write who, amplitude, speed, and end state per `shot-craft`, with a separate sentence for each character, and add a keyframe reference for rotation or complex camera movement. `fully_preserved` on the source video copies its entire picture. A video that only lends camera movement or rhythm is `reference generation`.
- Write the camera position as a spatial relationship: where it is, which way it films, which way the subject faces, what the background is (`shot-craft`).
- Special dialogue: speaking together is `The two children (S1,S2) shout together, <d>[English] {verbatim}</d>`. A line that runs across a cut takes `<scenetrans>` at the joint in both shots plus `continues seamlessly across the cut`; `<cutoff>` marks a line the end of the video cuts off.

## 11. How to trace failures

Triage and repair order belong to `references/methods/generationAndRevision.md`; generated-media inspection belongs to `visual-review`.

| Symptom | Check first |
|---|---|
| Slideshow or unplanned cuts | Section 2: missing or non-increasing cut times, or a time inside a shot. A cut has to show something new; for a slightly different angle, move the camera instead |
| The mouth keeps moving, or the wrong person speaks | Section 3: ending action, closed lips, speaker number |
| The host rejects the prompt | Section 8: the host's character limit |

## 12. Pre-handoff self-check

Check every item yourself before handing off, and fix what fails. In the reply name only the items that still fail or could not be checked, each with its reason; when there are none, add nothing. Keep the check out of the prompt body.

- [ ] The key set matches the inputs, in fixed order with verbatim names, and has no unused `<Video N>` / `<Audio N>` lines
- [ ] Fixed syntax is verbatim English, the prose keeps to one language, and `<d>` content and quoted on-screen text have their original wording
- [ ] No reference image, video or audio is bound next to a frame input, inline references included
- [ ] The frame line is present exactly when a frame input is bound, with the right final shot number and duration
- [ ] The first shot states every person's position, facing, and hands; the last shot ends on a held pose
- [ ] The touch that makes a pose names who is in front or behind, which way both face, which surfaces touch, and where the arms go
- [ ] Cut times increase within the duration; no other times appear in the description
- [ ] Every spoken line sits in `<d>` with a speaker number, an ending action, and closed lips
- [ ] Every bound reference is an `@{...}`; definitions match the body; a reference without an image is written as "to be added: {visual role or object}" and is not treated as bound
- [ ] Duration, reference counts, and length are within section 8
