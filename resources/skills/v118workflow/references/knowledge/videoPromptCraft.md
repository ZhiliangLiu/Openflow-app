# Video modes, model templates, and sound knowledge

Used for video preparation and acceptance. First read the confirmed storyboard, production units, and real references, then read only the templates applicable this time in this file; for style, use the currently confirmed entries in [visual styles](visualStyles.md); for shots, timing, and continuity, use [shot knowledge](shotCraft.md). This file absorbs the four model prompts from v1.1.8 and does not introduce another workflow's Seedance routing or default models.

## Choose the actual input mode first

| Confirmed capability and route | Usable legacy template | Production unit |
|---|---|---|
| Seedance 2.0 with actually available text multi-reference input | Three-part template below | One confirmed segment containing all its original sub-shots |
| Wan 2.6 with actual single-image first-frame support | English narrative single first frame below | One confirmed shot plus one first frame |
| Confirmed first/last frames requiring continuous shots | Visual/Motion/Camera/Audio/Narrative below | One confirmed continuous-action unit; the first-frame route in this workflow defaults to one unit per shot |
| Other actually available multi-reference modes | References/Instruction below | One confirmed segment; real storyboard images optional |

This table selects content templates; it is not a model compatibility allowlist. Check the media types/counts, modes, durations, resolutions, sound, and current node configuration supported by the model first. If no model is specified, confirm one first; do not choose Seedance just because "short drama" appears, and do not claim that 2.5 or other versions have been validated by the v1.1.8 templates.

The legacy `generateVideoPrompt` route priority was in practice: a custom model prompt bound and readable in the database → model name containing wan and 2.6 → name matching Seedance 2.0/2-0 → first/last-frame-related mode → multi-reference mode in string-array form → generic prompt configuration fallback. The Wan branch comment said "first and last frames", but the file actually loaded and the body text were both single-image first frame; do not require a last frame based on the comment. These are legacy routing facts; the current work does not access the legacy database or assemble legacy mode strings; the template the user explicitly chooses and the current schema take precedence.

The legacy generic template assumed it received 12 `videoDesc` fields, a storyboard image flag, and so on, but the real route ultimately injected only `videoDesc` and `duration`. During migration, read the complete storyboard, node outputs, and adoption records saved for this episode directly; do not assume a field actually existed just because the legacy template wrote about it.

## Content constraints shared by all templates

1. First list the unit source, original shot order, complete dialogue, sound, action start/end states, actual references, and total duration; do not regroup or merge confirmed shots.
2. One prompt serves only the current production unit. Descriptions in the opening or body must match the actual inputs; asset images carry identity/appearance, storyboard images carry that shot's composition, and do not describe a character three-view turnaround as a first-frame picture.
3. Images, video, and audio must be real media inputs, not URL strings, file names, or invented numbers. Verify the mapping between the unified input sequence and the provider's typed requests per [canvas execution](../canvasOperations.md); when the mapping cannot be proven, stop at pending confirmation and do not renumber on your own.
4. When a template contains {{ref N}}, it is only a host execution reference placeholder; fill in the number after reading back. Do not directly copy the legacy `@图N` / `@图片N` syntax; in particular, do not follow the old template in calling audio "images".
5. Speaker and sound ownership must be explicit. Ordinary dialogue has matching lip-sync; OS/VO must not make on-screen characters move their mouths along with it, and a listener reaction shot must not transfer the speaker. All dialogue keeps its original language and exact wording.
6. Write action as a visible process, speed, and end state; express emotion through posture/gaze/breathing; do not add dialogue, motivation, locations, characters, or decorative events.
7. Inherit the adopted scene lighting and visual style; do not invent dusk, cool tones, costumes, or wind direction based on legacy English examples. Keep the legacy template's lighting paragraph only when the confirmed input actually contains the corresponding information.
8. By default, use only real ambient and action sound; do not add score on your own. Separate in-frame text from off-screen subtitles; do not delete letters, signs, screen information, or explicitly requested subtitles from the script just to keep a default of "no text".
9. Duration must be explicit in the canvas configuration and dialogue capacity; even when the chosen writing template does not put seconds in the prompt body, do not leave it for the model to infer freely. The unit cap is the smaller of this workflow's 15 seconds and the actual model capability; if incompatible, return to storyboard confirmation.

## Seedance 2.0 Chinese text multi-reference

Reuse the legacy "three-part" template: first define subjects/scenes/props, then write all shots in the original shot order, and finally give brief style and stability constraints. Apply it only when this session confirms that this model and input mode are in use; do not force other models into this syntax.

### How to fill it in

- In the first part, bind each real reference to two or three verified stable features; use <Subject 1> for characters, <Scene 1> for scenes, and <Prop 1> for props; number the three label types separately. The labels are internal prompt references, not node IDs.
- When the same scene already has a confirmed continuation note, place it verbatim after the definitions as the first shot's starting state. Do not force a continuation note for the first segment of a new scene; when the previous segment's output has not actually been adopted, record only the planned state.
- One shot corresponds to one row of the original storyboard, with no skipped shots and no reordering. Organize each shot as "shot size and primary camera movement → action/expression → position and orientation → dialogue/sound effects".
- Use one primary camera movement per shot; use original shot numbers in the body and do not write an absolute timeline. The legacy template considered exact seconds unstable to express, hence this approach; the real duration is still configured on the node and kept in the unit note.
- Put dialogue in curly braces and sound effects in angle brackets; do not stuff internal asset IDs, tool calls, or review notes into the execution prompt.

~~~text
Define [verified stable identity features] in {{ref 1}} as <Subject 1> (Character A);
Define [confirmed spatial anchors] in {{ref 2}} as <Scene 1> (scene name);
Define [confirmed structural features] in {{ref 3}} as <Prop 1> (prop name).

[Preserve verbatim if present: the confirmed note continuing from the previous shot]

Shot 1: [shot size + one primary camera movement]. <Subject 1> is at [position] in <Scene 1>, facing [direction],
[visible progression of the confirmed action and expression], interacting with <Prop 1> [real interaction].
<Subject 1> says {original dialogue}, voice: [confirmed voice features or real audio reference]. <[specific sound source]>.
Shot 2: [next shot from the original storyboard, retaining identity, prop ownership, and the previous shot's end state].
[For a shot without dialogue, write only "no dialogue" and the actual sound effects; for OS/VO use the corresponding label and keep the character from lip-syncing]

[necessary short tags for the currently confirmed style]; subject identity and face stable, action continuous,
maintain clear character distinctions and spatial relationships, with no unjustified duplicates, watermarks, or off-screen overlay text.
~~~

Arrange voice only when there is speech. When a confirmed audio sample exists and the model supports that input, bind the character's real audio; when there is no sample, do not force the user to provide one. You may propose a concise voice plan covering "apparent age, pitch, timbre such as clear/hoarse, thickness, articulation, breath, speech rate, emotional features"; without confirmation, do not treat the legacy table's default voices by gender/villain identity as fact. There is no need to fill all nine dimensions, and do not promise voice control to a model without audio capability.

~~~text
Ordinary dialogue: <Subject 1> says {original dialogue}, voice: [confirmed description]; only this speaker's lips move.
Inner monologue: <Subject 1> inner OS {original dialogue}, voice: [confirmed description]; the mouth does not open or close with the voice.
Voiceover: voiceover VO {original dialogue}, [explicit sound source]; on-screen characters do not lip-sync to the narration.
No dialogue: no dialogue, <[required ambient or action sound]>.
~~~

Add only the constraints this unit needs to the constraint block. For ordinary multi-subject scenes, the number of people and distinguishing features may be stated explicitly to prevent cloning; when the plot genuinely includes twins, do not apply the legacy "no lookalike characters" rule to delete a character. Do not let a legacy example of multi-person dynamic action saying "static camera" override a tracking shot the user confirmed.

## Wan 2.6 single-image first frame

The input is one adopted first frame and one confirmed shot. Use an English narrative paragraph: style tone → subject action and environment → camera ending. There is no last frame and no reference numbering; the first frame is still passed in as a real image input.

Write only a few identity features verified from the first frame, and focus on how the subject moves next. Suggest emotion through action; for example, "gaze dropping, shoulders slowly sinking" must be confirmed performance, and must not be invented by the template. Do not pile up 4K, cinematic, and high quality, and do not change the dialogue language through English translation.

~~~text
[A concise sentence expressing the approved visual style.]
[Character name and a few verified identity features] begins in [the exact adopted first-frame state],
then [the confirmed action, pace and emotional progression], ending in [the confirmed end state].
[The verified setting, relevant object and spatial relationship; no invented scenery.]
[Only an already approved and consistent lighting constraint, if necessary.]
"[complete original-language dialogue]" — [Speaker] (dialogue / inner monologue, OS / voiceover, VO).
[Specific environmental and action sounds, or No dialogue where applicable.]
Captured in [starting shot size and angle], [the confirmed camera movement and endpoint],
as one continuous shot.
~~~

When there is no dialogue, delete the dialogue line and write No dialogue; when there is OS/VO, specify silent lips for the characters. The template body does not write seconds; the node duration still uses the confirmed value. The legacy route matching by name alone cannot prove that today's Wan node supports the same audio or duration; when capabilities conflict, adjust the plan and confirm first.

## General first/last-frame five-part template

Used for continuous shots the user has confirmed: the first frame gives the starting state, and the last frame is used only when the current mode supports it and it is actually needed. Describe subjects in plain text and do not number frames in the body; the start and end frame positions are bound by the real mode/inputs.

~~~text
[Visual]
[Character A]: [verified identity anchors], [starting position and posture], [speaking/silent].
[Character B, if present]: [verified identity anchors], [position], [speaking/silent].
[Confirmed setting, relevant prop and approved style.]

[Motion]
0s-[t1]s: [The first confirmed action and state change].
[t1]s-[total]s: [The subsequent confirmed action ending in the adopted end-frame state if supplied].

[Camera]
[Starting size and angle], [one continuous camera path and final framing],
single continuous take, no cuts.

[Audio]
[Actual planned interval]: "[complete original-language dialogue]" — [speaker] (dialogue, lip-sync active).
[OS/VO, if present, with silent lips; other characters remain silent].
[Specific environmental and action sounds].

[Narrative]
[The existing dramatic beat and its relation to this confirmed unit; no added event].
~~~

Use the timeline only with this template and when the real mode suits it; each segment must cover at least 1 second and continuously cover the confirmed total duration; allocate seconds according to dialogue capacity and action, without dividing into equal blocks or fabricating guarantees of precise control. Speaking state may change by interval; when different characters have dialogue, state who is speaking when and who is silent at other times; do not mark a character as permanently silent.

First and last frames must not show displacement/deformation that cannot be completed within the given duration, and "no cuts" must not be used to force two original scenes into one space. The legacy template example contained multiple storyboard shots, but its body required one continuous shot; if the current confirmed unit contains real cuts, return to mode/storyboard confirmation and do not delete shots to fit.

## General multi-reference References/Instruction

Suits other genuinely available multi-reference modes. Keep the "reference purpose list + English execution instructions" form; on-screen identity is carried by the real references, dialogue stays in the original language, and duration is explicit in the node configuration.

~~~text
[References]
{{ref 1}}: [Character A identity reference].
{{ref 2}}: [Confirmed scene reference].
[Only list other real inputs; describe their actual type and purpose.]

[Instruction]
[Approved visual style in a short phrase].
Shot [original number]: [Shot size and camera move].
The character from {{ref 1}} [confirmed action and expression],
[explicit screen position, facing direction and interaction],
in the environment of {{ref 2}}.
"[complete original-language dialogue]" — [speaker] (dialogue / inner monologue, OS / voiceover, VO).
[Specific physical sounds; other characters' lip-sync state when needed].
Shot [next original number]: [Next confirmed shot with matching continuity].
[Retain the confirmed ending state and exclude only unrequested overlays or duplicates].
~~~

If a storyboard image adopted for this shot is actually connected, you may add "Use {{ref N}} as the composition reference for shot K"; when there is no storyboard image, do not write that sentence or assign a fake number, and asset references remain valid. If the unit truly has no media input and the model allows it, use the confirmed pure-text route and readable subject names; do not pretend multi-reference inputs exist.

The legacy generic file simultaneously said "a single storyboard row does not cross shots" while using a cross-storyboard example, and also forbade all references when there was no storyboard image; the migration keeps its separation of references and body, based on this episode's confirmed units and real inputs. Use multiple shots only when the current model/mode and confirmed grouping allow it; do not infer from this template that all multi-reference models support shot changes.

## Action, sound, and shot vocabulary

Shot terminology must express the image precisely, not blindly copy legacy mappings. Extreme wide shot may be extreme wide shot, wide shot wide shot, full shot full shot, medium shot medium shot, medium close-up medium close-up, close-up close-up, extreme close-up extreme close-up. Do not translate every medium close-up as a facial close-up; when the composition area is ambiguous, state the crop explicitly.

Static is static camera; push in is push in/dolly in; pull out is pull back/dolly out; tracking is tracking shot; pan must specify pan left/right or tilt; crane is crane up/down; orbit is orbit around with the direction stated. Spatial verbs such as holding, standing beside, following behind, and sitting in must be consistent with the image and prop ownership. handheld, slow motion, and Dutch angle appear only when the confirmed storyboard needs them.

In English templates, descriptive sentences may be English, but original dialogue is not translated. Dialogue time may cross a listener reaction shot while the sound still belongs to the speaker; for OS/VO, both the audible information and the non-lip-synced relationship must be explicit. Converting pure text information to speech, highlighting line by line, or adding notification sounds are presentation plans that need confirmation; do not add them by default because a legacy template did.

## Episode record, pre-execution checks, and acceptance

Save in this episode's existing production notes/stage record:

- The template and rationale, current actual model/mode, segment or shot scope, target duration and specifications.
- The prompt paragraph corresponding to every original shot number, complete dialogue and speaker/OS/VO, sound sources, and lip-sync requirements.
- Actual reference types, order, purpose, source asset version, and current node; for first/last frames, note the start/end role; do not delete unready items and renumber.
- First-shot start state, previous segment's adopted result or planning basis, end state, and how the next segment connects.
- The complete execution prompt and the user-confirmed scope; do not mix review reports into the template body; keep review comments in a readable note.

After writing, read back the prompt, configuration, connections, and output baseline through node functions, and confirm that the actual plan the user approved is this one. Generation status follows [canvas execution](../canvasOperations.md); "generating", idle after a reload, or old output cannot prove this run succeeded.

During acceptance, look at the actual media's identity, action/prop contact, character left/right positions and gaze, shot order, dialogue completeness, sound source and lip-sync, whether the ending is cut off, and the actual junction state between adjacent segments. Write the evidence viewed and the location of issues item by item. When current tools cannot play/understand video or read audio tracks, have the user preview and report, and record "pending user verification"; file paths and success status cannot pretend that something has been watched or heard. Before the user adopts it, a successful video is still a candidate.

Based on v1.1.8 (cd3e7c4): data/modelPrompt/video/seedance2Multi-parameterMode.md, wan2.6Single-imageFirstFrameMode.md, universalFirstAndLastFrameMode.md, universalMulti-parameterMode.md, and src/routes/production/workbench/generateVideoPrompt.ts. The syntax and effects described by the legacy templates are not a tested promise for current models.
