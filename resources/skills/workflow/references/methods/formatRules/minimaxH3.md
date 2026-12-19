# MiniMax H3 prompt structure

Format and usage of MiniMax H3 video prompts. H3 reads the prompt as one timeline in order and generates audio and picture in the same pass. Always write emotion as body part, order and degree; do not write abstract emotion words.

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, always write `@{...}` semantic references in `<prompt>`; Openflow compiles them to `<Picture N>` / `<Video N>` / `<Audio N>` automatically, so never hand-write those tags in XML. For shots over 15 seconds or multi-segment chaining, use a 20-step quality tier (`MiniMax-H3`, not Turbo/Lite). For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — follow [long-video-chaining](../../../../long-video-chaining/SKILL.md) on demand for FL2V vs R2V mutual exclusion and handover wiring; it also covers shots over 15 seconds and multi-segment chaining. A cut, reverse angle, or intended time skip does not require same-camera handover wiring. A previous clip's tail frame is an ordinary reference by default; use it as `first-frame` only when that skill's continuous-take, face-inventory and frame-quality conditions pass, or bind a composed verified opening still instead, and never mix frame roles with reference roles in H3's mutually exclusive modes.

**For the H3 model prompt:** key names, shot markers, tags, vocabulary and fixed sentences are the model's fixed syntax and must be used in English as-is — do not translate them, change case, or coin new words. The narration inside key values follows the project content language; for a Chinese-language project, write it in Chinese.

Write literal visual language only: describe what the camera can see — shape, proportion, colour, material, texture, light, pose and motion — never metaphors, similes, idioms, chengyu or literary epithets; a noun appears only when that object should actually be in the frame; replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the concrete light, lens, material and framing they stand for. Quoted spoken dialogue is exempt. See the image-prompting literal visual language table for common figurative phrases and literal rewrites.

## 1. When to choose H3

The difference between the two formats is the structural carrier: H3 is "keys + one continuous timeline", Seedance is "blocks + layered positions". One film uses only one set.

| Need | Choose |
|---|---|
| Audio and picture in one pass, lip sync, multilingual dialogue | H3 |
| Write the retention degree per reference (fully preserved / partially preserved / transfer action only) | H3 six keys |
| Single duration or reference count exceeds the H3 limit | Seedance |
| Spatial geography, lighting contract, per-material physics, group locking written in detail | Seedance |

Switching formats mid-way inevitably loses something; acknowledge the loss before converting:

| Direction | What is lost | Remedy |
|---|---|---|
| H3 → Seedance | No equivalent for the four retention terms | Write "provides only X, the rest is given by the prompt" in the per-image responsibility sentence |
| H3 → Seedance | Speaker binding, ending action, mouth-lock sentence | Put them into Seedance's dialogue condition block |
| Seedance → H3 | Positive locking, per-material physics, lighting contract, spatial geography | Compress into prose and a few negations; precision will be lost |
| Seedance → H3 | Six cut types, shared reference numbering | Change to `[Shot N] At MM:SS.mmm`; switch to the four tag sets Subject / Picture / Video / Audio |

## 2. Capacity (time-sensitive)

Follow these values; when the user or the platform interface gives different numbers, use the new ones.

| Item | Starting value |
|---|---|
| Duration | Integer seconds 4–15 |
| Resolution | 768P or 2K |
| Frame rate | 24fps |
| Audio | Generated in the same pass as the picture; supports Chinese, English, French, German, Italian, Japanese, Korean, Portuguese, Russian, Spanish and Arabic |
| Aspect ratio | adaptive, 21:9, 16:9, 4:3, 1:1, 3:4, 9:16; pure text-to-video must give a concrete ratio |
| Reference limit | 9 images / 3 videos / 3 audio, no more than 12 files in total per request; audio cannot be the only reference |
| Mutually exclusive modes | Single-image anchoring and "reusable subject" are mutually exclusive; first-last frame anchoring uses only two images |
| Prompt limit | 7000 characters |
| Parameter surface | No seed, negative prompt, guidance; negations are written as prose (see section 9); node parameters do not go into the body |

## 3. Key structure

Key order is fixed. The difference between three keys and six keys is not level of detail, it is **whether there are reference relationships**.

**Three keys** (no subject reused across shots):

```
integrated_multimodal_description: {per-shot timeline; speaker (S1) and <d>[language] lines</d>; in-shot synchronized sound is also written here}
overall_soundscape: {ambient sound, action sounds, non-verbal human voice; audio reference relationships}
non_diegetic_music: {instruments, rhythm, dynamic changes; or N/A}
```

**Six keys** (raise when any of the following applies): the same character, scene or prop must be reused across shots; action transfer is needed; audio copy or reference is needed; the task type must be declared in summary; retention degree must be written per reference.

```
subject_definitions:
<Subject 1> {content}, from <Picture 1>, preserve {specific features}.
<Video 1> carries the {edit / continuation / structural role} (if applicable).
<Audio 1> provides copy or reference for <Subject 1> (S1) (if applicable).

summary:
{task type tag + main reference relationships, one paragraph}

retention_analysis:
{retention method for each reference}

detailed_description:
{written per shot in playback order, reference tags inlined where they take effect}

overall_soundscape:
{ambient sound, action sounds, non-verbal human voice; audio reference relationships}

non_diegetic_music:
{relationship between score and reference audio; or N/A}
```

Keep all six keys; delete the `<Video N>` / `<Audio N>` lines that are unused; write `N/A` when there is no score. Do not write summary and retention_analysis as picture description, otherwise the body becomes a manual and also eats up the character budget.

## 4. Shot markers

| Position | Writing |
|---|---|
| First shot | `[Shot 1]`, without a timestamp |
| Every following shot | `[Shot N] At MM:SS.mmm` |
| Timestamp | Strictly increasing, not exceeding the total duration |

Missing or non-increasing timestamps will cut it into a slideshow. Express distance changes with camera movement first; do not hard-cut into a new shot.

## 5. Inline tags

| Tag | Semantics |
|---|---|
| `<Subject N>` | Reusable content extracted from an asset: person, object, scene, clothing, prop, interface, style, action, effect |
| `<Picture N>` | The image itself as first frame, last frame, keyframe, composition anchor or storyboard plan |
| `<Video N>` | Source video being edited / continued, or providing shot, rhythm, timing structure, or carrying action transfer |
| `<Audio N>` | Audio being used: copy, or reference timbre, music, beat |

- When an image is used only to define a character, product, scene or clothing, write it in the `<Subject N>` definition and do not list `<Picture N>` separately; list it separately only when the image itself anchors some frame.
- One `<Subject N>` can reference images, videos and audio at the same time.
- In fixed sentences write the bare names `Image 1` / `Video 1`; in other positions write `<Picture N>` / `<Video N>`.
- A character `<Subject N>` preserves identity and body proportions, but its size in frame comes from `detailed_description`, not from the reference's framing; a location subject keeps its real dimensions. Write the scale items from [shot design section 8](../shotDesign.md#8-scale) inside each `[Shot N]` of `detailed_description` (or `integrated_multimodal_description` for three keys), next to the shot size and camera position.
- Identify a character `<Subject N>` and its body references by a stable visual role or appearance description, never by the character name; character names appear only inside quoted spoken dialogue (`<d>...</d>`). On first appearance pair the character with one fixed visual anchor phrase for hair, outfit and build, reuse it verbatim across shots, and afterwards refer by pronoun or visual role. In XML source a bare character reference compiles to the model marker plus visual description without the name; `#name` is for text prompts and quoted dialogue only.

## 6. Dialogue and lip sync

| Form | Writing |
|---|---|
| Single-person dialogue | `(S1): <d>[language] {verbatim}</d>` |
| Multiple people speaking together | `(S1,S2): <d>[language] {verbatim}</d>` |
| Voice-over | Declare off-screen, visible characters keep their lips closed |
| Continued across shots | `<scenetrans>` |
| Cut off mid-way | `<cutoff>` |
| No dialogue | Explicitly write "no lines, lips closed throughout" |
| On-screen text | Quote the verbatim text with English double quotes: `written "{verbatim}"` |

Number speakers in speaking order `(S1)`, `(S2)`, and reuse the same number for the same person in later shots; write identity, tone and action outside the tag.

**Get lip sync right at the generation layer; do not leave it to post-production**:

1. At most one line per shot inside `<d>`; split long lines into shots — long lines are the number one cause of lip drift.
2. Follow each line with an ending action (turn the head, set down the cup, lower the eyes) and write that the lips close; otherwise the mouth keeps moving after speaking.
3. Use medium-close or closer shot sizes for dialogue shots; do not gamble on lip sync when the subject is too small.
4. Describe tone and rhythm in the voice description (low and slow); keep the same character's timbre description identical word for word across shots.
5. When using an audio reference, cut it to the target segment, leave a little silence at start and end, and match the length to the video.
6. Lines must go into `<d>`; if they are not quoted, the voice becomes voice-over and the mouth does not move.

## 7. Fixed vocabulary

**Task types** (for summary, can be combined with `+`): `keyframe completion` / `reference generation` / `video editing` / `video continuation` / `audio reuse` / `audio reference`

**Retention words** (for retention_analysis):

- Visual: `fully_preserved` (list the specific unchanged features) / `partially_preserved` (state which part changed) / `attribute_transfer` / `weak_reference` (same category only)
- Audio: `fully_copy` / `partially_copy` / `reference` / `weak_reference`

**Camera movement**:

| Type | Word |
|---|---|
| Zoom | Zoom In / Zoom Out |
| Depth | Push In / Pull Out |
| Lateral | Truck Left / Truck Right |
| Vertical | Pedestal Up / Pedestal Down |
| Pan/tilt | Pan Left / Pan Right / Tilt Up / Tilt Down |
| Orbit | Arc Shot |
| Follow | Tracking Shot |
| Subjective | POV |
| Roll | Roll Clockwise / Roll Counterclockwise |
| Shake | Shake Slightly / Shake Strongly |
| Static | Static Shot |

Modifiers follow the camera movement word: amplitude `with small amplitude` / `with large amplitude`, speed `at slow speed` / `at fast speed` (omit when medium). Write camera movement as sentences, not parenthetical instructions. To lock the frame you must write `Static Shot`.

## 8. Fixed sentences

Use them verbatim; do not add or remove words. The alignment sentence occupies its own line and is written before the body keys.

```
Single-image anchoring (first frame):
For the target video, at 0.00 seconds, <Picture 1> from [Shot 1] is fully referenced.

Two-image anchoring (first frame + last frame):
Picture 1 from [Shot 1] aligns to 0.00 seconds; Picture 2 from the actual final [Shot N] aligns to the exact S.SS-second end time.

Single-image anchoring (last frame only):
<Picture 1> from the actual final [Shot N] aligns to the exact S.SS-second end time.

Mid-frame anchoring:
At {MM:SS.mmm}, the composition aligns to <Picture N>.

Action transfer:
Use Image 1 for the subject's appearance and identity.
Use Video 1 for the body movement only.
The subject from Image 1 performs the same movement as Video 1,
in a plain studio with soft even lighting, full body in frame.
```

When there is no image anchoring, there is no alignment line, and the body starts with `integrated_multimodal_description:`. Write the retention statement for action transfer into retention_analysis: `The body movement, rhythm and blocking of Video 1 are transferred with attribute_transfer to <Subject 1>, preserving the performance timing but not copying the picture.`

## 9. Negation and the capability boundary of references

**There is no negative prompt; prose negation is the only negative control**, written at the end of detailed_description or on its own line. Three things must be locked:

- **An object mentioned in a line is not a picture object**: when the line says "I remember that gun", the picture should not show a gun.
- **If you do not want a score, explicitly write "no score"**; if you want a score, write instruments, rhythm and dynamics, and do not also write `N/A`.
- **A character or group that should not appear gets its own line.**

Ask yourself item by item: what is the model most likely to draw too much, draw too little, move which prop, change which piece of clothing. Writing the negation as "no strange things" leaves the model not knowing what to lock.

**Action transfer is semantic-level following, not skeletal-level locking**: the transfer sentence states `body movement only`; retention_analysis uses `attribute_transfer` and writes "does not copy the picture"; for each action write who, does what, amplitude, speed and end state; for rotation or complex camera movement add a mid-frame anchor; when multiple characters are in frame, give each a separate action sentence. Writing only "reference the video's action" will move the appearance along with it; writing the retention item as `fully_preserved` will copy the entire picture.

**Write the camera position as a spatial relationship**: where the camera is, which way it films, which way the subject faces, what the background is — write at least two of these four. The background is the anchor for verifying the camera position; when the camera position changes, the background description must change with it; in a shot/reverse-shot pair the two directions are opposite and the camera positions are paired to the sides (A films B from behind the right shoulder, so B films A from behind the left shoulder). Writing only "over-the-shoulder shot" will give a random height and orientation.

## 10. How to trace failures

Map each failure to one line below, and change only the root cause of that line.

| Symptom | Root cause | Fix |
|---|---|---|
| Wrong actions, jumbled order | Not written by time, multiple main changes per shot | Write shot by shot and beat by beat, one main change plus end state per shot |
| Stiff expressions, like a statue | Emotion not made physical, non-speaking characters given no instruction | Add gaze, eyelids, mouth corners, breathing, hands |
| Lip sync jumping, drifting | No-dialogue shot without mouth lock, speaker unbound, long line not split, no ending after the line | Follow the six lip-sync items in section 6 |
| Voice becomes voice-over, mouth does not move | Line not inside `<d>` | Put the line into `<d>` |
| Character drift, outfit change | Retention items did not list specific features, clothing state undeclared | Add the `<Subject N>` definition and preserved features; when the outfit changes, change the description |
| Shots cut randomly, turns into a slideshow | Timestamps missing or not increasing | Increase the timestamps, use camera movement for distance changes |
| Wanted a locked frame but it moves | `Static Shot` not written | Add `Static Shot` |
| Wrong music | Score written with abstract words, or the audio keys contradict each other | Write instruments, rhythm, dynamics, or `N/A` |
| Background flips | Rotation camera movement given only one background reference | Add a mid-frame anchor |
| Person oversized against the room, furniture tiny | Size taken from each reference's framing; no frame share or same-depth comparison | Add frame share and a centimeter comparison with a fixed object in that `[Shot N]`; for exact scale anchor a composited first frame |

One-sentence final check: mentally walk through shot by shot; in every shot you can see the picture, hear the sound, and know how the camera moves.

## 11. Pre-handoff self-check

Check every item before handing off each prompt. Report the result in the reply, one item per line, writing the basis for each item (for example "reference numbers: this prompt uses 1–3 consecutively, definitions consistent with the body"); write "unchecked" when unsure, do not write a vague "all passed", do not merge them into one paragraph; do not paste them into the prompt body.

- [ ] The complete prompt text is saved somewhere: in the generation node XML under `canvases/<canvas>/nodes/`, or in a working draft file in the project directory; not only in the conversation
- [ ] When several prompts are written in one file, each is a complete text usable on its own: do not write "same as the previous one"
- [ ] The description does not paste art style text and does not restate the art style (the reference image already carries the style); only when this prompt has no reference image at all, put the Library style entity reference or its approved description at the beginning of the first description key (`integrated_multimodal_description` for three keys, `detailed_description` for six keys), matching the style entity description word for word
- [ ] Key names, tags and fixed vocabulary are written in English as in this document, and the key order is unchanged
- [ ] Negations appear only as prose at the end of the description; the rest of the body is positive state
- [ ] Check the opening against the first beat shot by shot: actions already completed in the opening are not done again in the description; the character's position and facing (face, torso, vehicle front) stay consistent
- [ ] Perform only the actions within this storyboard's scope: do not redo what the previous one finished, do not do the next one early
- [ ] Check once which side the camera is on: a person facing away from the camera has no visible face, so do not write light and expressions on the face; people and animals present in the previous prompt must either be in frame or have their exit written clearly; one hand holds only one thing at a time
- [ ] Timestamps increase shot by shot and add up to this prompt's duration; because this prompt's duration is an integer number of seconds, it falls within the single-request range
- [ ] All lines are inside `<d>` and word-for-word identical to the script; at most one line per shot inside `<d>`; shots without dialogue state that the lips are closed
- [ ] Every line has enough time window to be spoken: characters ÷ seconds of the time window ≤ 5; calculate it sentence by sentence and write it into the self-check; if it exceeds the limit, split the shot or lengthen it
- [ ] `<Subject N>` and `<Picture N>` are numbered consecutively from 1, with definitions consistent with the body; references that do not yet have an image are written as "to be added: {visual role or object}" and are not treated as already bound
- [ ] Every shot that shows a person together with a location or prop reference states shot size, the person's share of frame height and a same-depth size comparison with a fixed object (shotDesign scale rules)
