# MiniMax H3 prompt structure

Format and usage of MiniMax H3 video prompts. H3 reads the prompt as one timeline in order and generates audio and picture in the same pass. Shot craft belongs to `shot-continuity`, `cinematography`, `motion-design`, and `performance-direction`; general prompt wording to `references/methods/promptWriting.md`.

Inside a generation node XML file under `canvases/<canvas>/nodes/<id>.xml`, write semantic `@{...}` references in `<prompt>` only; Openflow compiles them to `<Picture N>` / `<Video N>` / `<Audio N>` markers in the compiled preview, so never hand-write those tags in XML. Source syntax and node structure belong to `protocol/mentions` and `protocol/gen-node`. For shots over 15 seconds, multi-segment chaining, role exclusivity, and handover wiring, follow skill `long-video-chaining` on demand and check the active model schema or tier selector for the quality-tier option; a cut, reverse angle, or intended time skip needs no same-camera handover wiring. A previous clip's tail frame is an ordinary reference by default, and H3's mutually exclusive modes never mix frame roles with reference roles.

**For the H3 model prompt:** key names, shot markers, tags, vocabulary, and fixed sentences are the model's fixed syntax and must be used in English as-is—do not translate them, change case, or coin new words. The narration inside key values follows the project content language; for a Chinese-language project, write it in Chinese.

Write literal visual language only; see skill `image-prompting` section "Literal visual language". Quoted spoken dialogue is exempt.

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

## 2. Capacity

Current limits below; recheck the active model schema or Inspector UI when it gives different numbers.

| Item | Current value |
|---|---|
| Duration | Integer seconds 4–15 |
| Resolution | 768P or 2K |
| Frame rate | 24fps |
| Audio | Generated in the same pass as the picture; supports Chinese, English, French, German, Italian, Japanese, Korean, Portuguese, Russian, Spanish, and Arabic |
| Aspect ratio | adaptive, 21:9, 16:9, 4:3, 1:1, 3:4, 9:16; pure text-to-video must give a concrete ratio |
| Reference limit | 9 images / 3 videos / 3 audio, no more than 12 files in total per request; audio cannot be the only reference |
| Mutually exclusive modes | Single-image anchoring and "reusable subject" are mutually exclusive; first-last frame anchoring uses only two images |
| Prompt limit | 7000 characters |
| Parameter surface | No seed, negative prompt, guidance; negations are written as prose (see section 9); node parameters do not go into the body |

## 3. Key structure

Key order is fixed. The difference between three keys and six keys is not level of detail, it is **whether there are reference relationships**.

Tag forms in the key examples are compiled preview only — write semantic `@{...}` in XML source.

**Three keys** (no subject reused across shots):

```
integrated_multimodal_description: {per-shot timeline; speaker (S1) and <d>[language] lines</d>; in-shot synchronized sound is also written here}
overall_soundscape: {ambient sound, action sounds, non-verbal human voice; audio reference relationships}
non_diegetic_music: {instruments, rhythm, dynamic changes; or N/A}
```

**Six keys** (raise when any of the following applies): the same character, scene, or prop must be reused across shots; action transfer is needed; audio copy or reference is needed; the task type must be declared in summary; retention degree must be written per reference.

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

Keep all six keys; delete the `<Video N>` / `<Audio N>` lines that are unused; write `non_diegetic_music: N/A` when there is no score. Do not write summary and retention_analysis as picture description, otherwise the body becomes a manual and eats the character budget.

## 4. Shot markers

| Position | Writing |
|---|---|
| First shot | `[Shot 1]`, without a timestamp |
| Every following shot | `[Shot N] At MM:SS.mmm` |
| Timestamp | Strictly increasing, not exceeding the total duration |

Missing or non-increasing timestamps will cut it into a slideshow.

## 5. Inline tags

Tag examples are compiled preview only — write semantic `@{...}` in XML source.

| Tag | Semantics |
|---|---|
| `<Subject N>` | Reusable content extracted from an asset: person, object, scene, clothing, prop, interface, style, action, effect |
| `<Picture N>` | The image itself as first frame, last frame, keyframe, composition anchor, or storyboard plan |
| `<Video N>` | Source video being edited / continued, or providing shot, rhythm, timing structure, or carrying action transfer |
| `<Audio N>` | Audio being used: copy, or reference timbre, music, beat |

- When an image is used only to define a character, product, scene, or clothing, write it in the `<Subject N>` definition and do not list `<Picture N>` separately; list it separately only when the image itself anchors some frame.
- One `<Subject N>` can reference images, videos, and audio at the same time.
- In fixed sentences write the bare names `Image 1` / `Video 1`; in other positions write `<Picture N>` / `<Video N>`.
- A character `<Subject N>` preserves identity and body proportions; its size in frame comes from the description, not the reference's framing, and a location subject keeps its real dimensions. Write scale per `references/methods/shotDesign.md` section 8 inside each `[Shot N]` of `detailed_description` (or `integrated_multimodal_description` for three keys), next to shot size and camera position.
- Identify a character `<Subject N>` and body references by a stable visual role or one fixed visual anchor phrase (hair, outfit, build), never by character name; names appear only inside quoted spoken dialogue (`<d>...</d>`). See `references/methods/promptWriting.md` and `protocol/mentions`.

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

Number speakers in speaking order `(S1)`, `(S2)`, and reuse the same number for the same person in later shots; write identity, tone, and action outside the tag.

1. At most one line per shot inside `<d>`; split long lines into shots—long lines are the number one cause of lip drift.
2. Follow each line with an ending action (turn the head, set down the cup, lower the eyes) and write that the lips close; otherwise the mouth keeps moving after speaking.
3. Lines must go into `<d>`; if they are not quoted, the voice becomes voice-over and the mouth does not move.
4. Silent shots explicitly write "no lines, lips closed throughout". Voice tone, timbre consistency, shot size for dialogue shots, and audio-reference preparation follow `references/methods/sound.md` and `performance-direction`.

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

Compiled preview only — write semantic `@{...}` in XML source. Use these fixed sentences verbatim; do not add or remove words. The alignment sentence occupies its own line and is written before the body keys.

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

**Action transfer in Openflow source:** keep the fixed action-transfer sentences verbatim in `<prompt>` and write the subject and motion source as semantic `@{...}` references in the same prompt (for example the subject appearance reference and `@{<video-node>}` for the body-movement source). The compiler numbers bound references in slot order and expands them to `<Picture N>` / `<Video N>` and `Image N` / `Video N`; the fixed sentences' `Image 1` / `Video 1` names refer to those compiled numbers. Never hand-write `<Picture N>`, `<Video N>`, or `<Audio N>` tags in XML source.

## 9. Negation and the capability boundary of references

**There is no negative prompt; prose negation is the only negative control**, written at the end of detailed_description or on its own line. Three things must be locked:

- **An object mentioned in a line is not a picture object**: when the line says "I remember that gun", the picture should not show a gun.
- **If you do not want a score, explicitly write "no score"**; if you want a score, write instruments, rhythm, and dynamics, and do not also write `N/A`.
- **A character or group that should not appear gets its own line.**

For precise negation wording, follow `references/methods/promptWriting.md`.

**Action transfer is semantic-level following, not skeletal-level locking**: the fixed sentence states `body movement only`; retention_analysis uses `attribute_transfer` and says the picture is not copied; never write `fully_preserved` for the source video or the entire picture is copied. Write each action's who, amplitude, speed, and end state per `motion-design`; add a mid-frame anchor for rotation or complex camera movement, and give each character a separate action sentence.

**Write the camera position as a spatial relationship** (where the camera is, which way it films, which way the subject faces, what the background is); see `references/methods/shotDesign.md` and `cinematography` for camera placement, reverse-shot pairing, and background anchors.

## 10. How to trace failures

Failure triage and repair order belong to `references/methods/generationAndRevision.md`; generated-media inspection belongs to `visual-review`.

## 11. Pre-handoff self-check

Check every item before handing off each prompt. Report the result in the reply, one item per line, writing the basis for each item (for example "reference numbers: this prompt uses 1–3 consecutively, definitions consistent with the body"); write "unchecked" when unsure, never write a vague "all passed", never merge items into one paragraph, and never paste the self-check into the prompt body. General delivery, source-versus-compiled, dialogue-timing, continuity, and scale checks belong to skill `video-prompting`, `references/methods/sound.md`, `shot-continuity`, and `references/methods/shotDesign.md`.

- [ ] The key set is three keys or six keys exactly, in fixed order, with key names kept verbatim; unused `<Video N>` / `<Audio N>` lines are deleted and `non_diegetic_music` is `N/A` or names instruments with no contradiction
- [ ] Key names, tags, shot markers, camera words, and fixed sentences are English verbatim; key values follow the project content language; the prompt does not paste or restate art style when references carry it (with no reference image at all, the Library style entity reference or its approved description starts the first description key)
- [ ] An image anchoring frame 0 has the alignment sentence on its own line before the body keys; with no image anchoring there is no alignment line and the body starts with `integrated_multimodal_description:`
- [ ] Shot markers are `[Shot 1]` without a timestamp, then `[Shot N] At MM:SS.mmm`; timestamps strictly increase, do not exceed the total duration, and add up to the prompt duration
- [ ] Dialogue uses `(S1): <d>[language] ...</d>` with at most one line per shot, followed by an ending action and closed lips; silent shots explicitly write "no lines, lips closed throughout"
- [ ] Negations appear only as prose at the end of the description; the rest of the body is positive state
- [ ] XML source uses semantic `@{...}` only and no hand-written `<Picture N>` / `<Video N>` / `<Audio N>` tags; compiled `<Subject N>` / `<Picture N>` numbering runs consecutively from 1 with definitions consistent with the body; references without an image are written as "to be added: {visual role or object}" and are not treated as already bound
- [ ] Duration is an integer 4–15 seconds, the prompt is at most 7000 characters, and references are within current limits (9 images, 3 videos, 3 audio, 12 files total; audio is not the only reference); recheck the active model schema or Inspector UI when limits differ
- [ ] Reference roles and mutually exclusive modes match the active model schema or Inspector UI; frame roles never mix with reference roles on one node
