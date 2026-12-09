# Shot design, performance, and review knowledge

Used for the director plan, storyboard table, and continuity checks within a scene. In the director stage, apply only "Scene breakdown and performance basis"; apply the remaining methods in the storyboard stage. This file does not authorize creating production nodes early or rewriting the final plot. Parameters, real nodes, and generation capabilities are still read per [canvas execution](../canvasOperations.md).

Reading order: scene breakdown and performance basis → shot grammar → space and continuity → dialogue and duration → review. When a specific art style is involved, read the currently confirmed style in [visual styles](visualStyles.md), and do not turn style examples into plot facts.

## Scene breakdown and performance basis

A scene is continuous drama in the same time and space. Prefer the formal script's scene labels; when there are none, split scenes at location changes, time jumps, or the end of a continuous passage. Record scene by scene:

- The number of dialogue lines and the original character count, including dialogue, monologue, OS, and VO; record zero when there is no dialogue. In the director stage, only count; do not predefine the shot count. In the storyboard stage, reread the original text for timing; do not treat a statistical summary as the complete dialogue.
- Emotional intensity from 0 to 10, emotional tone and changes, such as "testing → disappointment → resolve". Intensity is a planning judgment, not a score the actor must exaggerate to.
- The emotional moment the audience most needs to see, character identity and prop states, key spatial distances, specific ambient sound sources, and shooting difficulties.
- Propose action bridges, B-roll, or fades only between scenes that genuinely need continuity. Newly added transitions must be marked as proposed additions and await confirmation; do not mechanically add a B-roll shot between every two scenes.

When turning emotion into visible performance, first find action already present in the script, then explain it through amplitude, speed, breathing, gaze, and posture; do not invent additional plot action. Use the following correspondences to refine confirmed performance:

| Performance goal | Visible basis | Should not be replaced with |
|---|---|---|
| Suppressed anger | Tightened jaw, gradually tightening grip, unbroken gaze, a short pause before speaking | Object throwing or shouting without basis |
| Sad but holding it in | Slower blinking, interrupted breathing, tightened lips, head lowered to avoid eye contact | Tears in every shot or sudden breakdown |
| Testing and hesitation | Glancing at the other person before speaking, a gesture stopped halfway, weight not fully shifted forward | Adding another round of dialogue |
| Resolve | Steady gaze, movements drawn inward, clear posture, settled sentence endings | Empty words such as "resolute, epic" |
| Contempt | A confirmed sneer, raised chin, brief sidelong glance, and interaction distance | Turning an existing sneer into "about to curl the corner of the mouth" |

Listener reactions serve what is being said: when a look, breath, or small postural change is enough, do not add action that competes for focus. Background performers should maintain in-scene reaction only with micro-actions such as blocking, glancing, lowering the head, or clenching; do not add lines or promote them into a second lead. Confirmed special performance takes precedence; do not reshape a character's personality with a vocabulary list.

## Shot grammar

First ask "what new information does this shot give the audience", then choose shot size, angle, and movement. Cuts may occur at location/time changes, subject transfers, important action beats, or meaningful changes in shot size; small actions, subtle expression changes, and continuous dialogue within the same frame do not need to be cut into pieces item by item.

Establishing a scene usually takes 1–2 shots: a wide shot slowly pushing in that introduces both environment and subject, or a full view of the environment followed by a full shot of the subject. Continuously shooting a courtyard gate, wall, and window lattice without advancing information can be combined into one shot that includes the space before and after. The legacy rule of "about 1–2 shots per 50–100 characters" can only be used to check whether the breakdown is abnormal; do not mechanically produce shots by character count.

### Shot sizes and information purpose

| Shot size | Composition basis | Information it suits | Available English expression |
|---|---|---|---|
| Extreme wide shot | Full view of the environment, people very small | Establishing, scale, isolation, the disparity between people and environment | extreme wide shot / establishing shot |
| Wide shot | People and surrounding spatial relations are clear | Travel path, distance between people, introducing space | wide shot |
| Full shot | Complete full body in frame | Entrance, complete body action, relationship between people and props | full shot / full body |
| Medium shot | Waist-up or knee-up according to the required action | Conversation, upper-body action, relationship between two people | medium shot; specify knee shot when a knee-up composition is needed |
| Medium close-up / half body | Chest-up or waist-up with an explicit crop position | Emotional change, dialogue emphasis, hands and face in the same frame | medium close-up / upper body / half body |
| Close-up | Face or a key object in part | Decision, subtle reaction, key clue | close-up / face focus |
| Extreme close-up | A very small detail | Decisive detail, brief emphasis of extreme emotion | extreme close-up / macro detail |
| Over-the-shoulder shot | Foreground shoulder/back forms a relationship with another person | Dialogue, pressure, gaze ownership | over-the-shoulder shot |

The legacy table described every medium shot as "knee-up", but crop definitions differ across model vocabularies; add terminology based on the confirmed composition area, and do not rely on a single English label. Extreme close-ups are not the norm; the legacy "2–3 times per film" is a reminder for restraint, not a quota to meet in every episode.

Shot size can tighten from far to near or release from near to far. Three consecutive shots at the same size without a change in information or relationship need checking; a narrative reason for intentionally maintaining the same composition may be kept. A sudden cut from a full view to a key detail can be used for revelation; do not create extra shots for the sake of "step-by-step progression".

### Angles, viewpoints, and camera movement

Angle describes where the camera observes the subject from; camera movement describes how the camera moves over time. A high or low angle is not movement by itself.

| Choice | Narrative use | What the writing must specify |
|---|---|---|
| Eye level | Equal exchange, objective observation | Relationship between the camera and the characters' eye line |
| High angle / looking down | Spatial relationships, being suppressed or observing from outside | Who is above, which subject is being looked at; do not automatically assign a weak identity to the character |
| Low angle / looking up | Scale, pressure, looking up | Observation object and starting camera position; do not change the plot's power relationship through angle alone |
| Over-the-shoulder / reverse shot | Observer and observed in dialogue | Who is in the foreground, which side the shoulder is on, the far person's gaze |
| POV | What the character sees | Whose viewpoint it is and what is seen; do not mix it with an external omniscient camera |
| Tilted camera | Confirmed instability | Purpose of the tilt; do not tilt every shot as decoration |
| Push in / pull out | Focusing on discovery, emotional tightening / revealing the whole, releasing a relationship | Start frame, endpoint, and speed, such as "wide shot slowly pushing in to medium close-up" |
| Pan | Searching, gaze transfer, showing space | Fixed camera turning left/right or up/down and where it lands |
| Move / tracking shot | Following a character through space | Movement direction, whom it follows, where it goes; do not confuse it with zooming |
| Crane / orbit | Revealing spatial levels, changing observation direction | Start and end camera positions, subject position, and whether the axis is crossed |
| Static | Let performance or objects carry the change | Write "static"; do not replace it with a vague "cinematic feel" |

Arrange only movements that can be executed in the same shot. The legacy Seedance 2.0 template required one primary camera movement per shot; apply that constraint when converting to [video prompts](videoPromptCraft.md). Other modes also must not pile push, pull, pan, and rotation into one short shot without basis.

A one-take shot suits following a character through the same space, continuous action, or slowly changing the observation angle. Write the start frame, path, end frame, and new information encountered along the way. The legacy technique allowed such long takes with continuously updating information to extend to about 12 seconds; this is not guaranteed by current models. Use it only with confirmed continuous shots and model support, and do not force multiple original shots into one just to create fewer nodes.

## Space and continuity

After the space is clearly established for the first time in each scene, build a simple baseline:

~~~text
Scene / confirmed storyboard version
Character A: front left, 3/4 front facing right, looking at Character B; letter in right hand
Character B: back right, 3/4 front facing left, looking at Character A; table between them
Change point: shot 3, A puts down the letter and takes two steps toward the right side of the table; shot 4 continues from the changed blocking
~~~

Describe positions using a left/center/right × front/middle/back nine-cell grid: front left, front center, front right, middle left, middle center, middle right, back left, back center, back right. Front and back mainly refer to depth from the camera; height is written separately, and "kneeling" must not automatically equal foreground. Write the baseline and change points in this episode's text node or storyboard note; do not invent node data fields.

- For dialogue/confrontation, determine the interaction axis first. Ordinary reverse shots keep screen left/right and gaze correspondence: the person on the left looks right, and the person on the right looks left. Do not make both people face the camera for no reason just to show both faces.
- 180° continuity constrains the space the audience can understand; it does not forbid character movement. Blocking, head turns, and the camera crossing the axis need a visible establishing process in the confirmed storyboard; later shots continue from the new baseline.
- Orientation follows, in order, explicit directions in confirmed images, interaction partner and space, and the existing baseline. An over-the-shoulder foreground is usually the shoulder and back, and the far person faces the interaction partner; when information that affects meaning is missing, first form a plan pending confirmation, and do not force a decision about which way the face turns based on emotion.
- Check adjacent shots for character position, action completion, which hand holds an object, prop ownership, eye line, and costume state. If an arm is raised halfway in the previous shot, it cannot return to the side in the next shot without a transition.
- Do not force all characters in the scene into a close-up, but the presence of in-scene characters must have an understandable anchor in adjacent shots or the same segment: background, partial view, over-the-shoulder, reaction shot, or an established off-screen position. Sound can establish an off-screen presence, but it cannot pretend that the person's appearance has already been seen.
- Local back views, hands, and recognizable silhouettes also follow the corresponding asset version. Unjustified duplicate characters, identical clones, or missing key present characters should be raised as issues; when the plot clearly has twins, do not apply a "no twins" rule to delete a character.
- Identity, costume, expression, and action in a reflection should be at the same moment as the physical subject; do not treat the reflection as an additional second person. Judge visible parts and correspondence by mirror/water orientation, subject posture, and camera position; a water surface may distort according to material and ripples. Do not treat the legacy statement "subject faces right → all reflections face left" as a universal physical rule, and do not mechanically flip horizontally.

Segment boundaries can connect through action, emotion, gaze, or sound source. Record "previous segment's actual/planned end state → this segment's start state": a movement match continues the action progress, and a static match continues the final state. The legacy storyboard table suggested movement matches across segments, while the legacy panel assumed continuous action did not cross groups; this skill follows confirmed storyboard boundaries and does not force-freeze action or create extra transitions. Mark states that have not been generated as "planned"; do not claim they are a viewed last frame.

Use hard cuts by default within a scene; use confirmed B-roll, sound bridges, dissolves, or fades when crossing time/space or a large emotional gap. The legacy general table's "always add 2–3 seconds of B-roll between scenes" gives way to the director execution document's rule of "add only when necessary". A scene change may re-establish the position baseline; do not force one physical action to connect across different locations.

## Dialogue and duration

Original dialogue text, complete characters, and confirmed events take precedence over duration heuristics. Preserve dialogue, OS, VO, system announcements, and on-screen text that must be conveyed word for word and mark their source. English prompts also do not translate the original dialogue inside quotation marks. Record pure on-screen text separately with its original text and presentation method; the legacy practice of converting everything to VO, highlighting line by line, and adding ticking sounds is a production plan that may be proposed, but without confirmation do not turn a silent text message into extra narration or add sound effects.

| Tone | Planned speech rate | Usage |
|---|---|---|
| Urgent, arguing | About 4 characters/second | The legacy execution layer's fast rough estimate |
| Normal statement, everyday dialogue | About 3 characters/second | Leaves room for natural pronunciation and sentence endings |
| Deep feeling, sadness, contemplation | About 2 characters/second | Gives time for breath, pauses, and reactions |
| Whispering, weak | About 2 characters/second or slower in practice | Do not eliminate performance by compressing the speech rate |

The default SOP uses the legacy execution layer's 4 characters/second plus the review layer's pauses and head/tail margins; the 3/2 characters/second in the table above come from legacy general techniques and are performance-oriented options. When a slower plan is needed, follow the user's existing requirement, or first explain the impact on duration and segment count and obtain confirmation. Do not automatically let general techniques override execution-layer defaults and then claim the counts match the legacy SOP exactly.

The minimum planned duration can be calculated as "dialogue character count ÷ adopted speech rate, rounded up + required punctuation pauses (about 0.3–0.5 seconds each) + head and tail safety margin totaling about 1 second"; when using an emotional performance plan, add the necessary transition margin (about 0.5 seconds). Do not double-count the same pause; actual language, speech rate, and user performance requirements take precedence. A rough dialogue estimate differs from the script stage's whole-episode estimate of about 150 characters per minute, and it is not the actual duration of the generated video.

For example, 24 characters of dialogue at the default 4 characters/second is about 6 seconds; two obvious pauses total about 0.8 seconds, plus about 1 second of lead-in and tail-out, gives a planned duration of about 8 seconds. If 3 characters/second is confirmed, it is about 10 seconds. Neither plan may provide only the base reading time and cut words off. If the real performance or model capability cannot meet the fixed duration, re-split segments by meaning and return to storyboard confirmation.

- For continuous dialogue/VO longer than 20 characters, prefer splitting at semantic pauses into continuous shots, changing shot size or cutting to a listener reaction shot, while the sound still belongs to the original speaker. The dialogue may be recorded in full on the first line with the sound continuation range for later shots stated explicitly; do not make the model repeat the entire sentence in every shot.
- A semantic unit that cannot be split may stay in one shot, carried by an expression change, physical progression already in the script, or reasonable camera movement; do not add unjustified action just to "keep it moving", and do not delete words to force the duration.
- A static shot with no new information should be checked for dragging after about 6 seconds; this is a legacy attention heuristic, not a rule that every shot without dialogue over 6 seconds is unusable.
- Action density reference: 2–3 seconds holds about 1 beat, 4–6 seconds about 2 beats, and 7 seconds or more about 3 beats. A beat can be one physical action, one primary camera movement, or one short line of dialogue; complex contact action needs more time, and multiple elements must not be mechanically packed in at once.
- Leave about 0.5 seconds at the head and tail to avoid cutting off key dialogue just as it starts. The total segment still follows the smaller of this workflow's 15 seconds and the current model limit, and verify the discrete selectable durations; the legacy general table's 8-second single shot and 12-second long shot are only for spotting crowding or dragging.

Sound is divided into environmental sound sources and action sound sources, for example "wind through the window gap, the base of a cup touching the table". Do not replace specific sounds with "sad music, grand atmosphere". Do not add score by default; music explicitly required by the script or user remains a separate requirement to execute, and formal plot content or real instrument performance must not be deleted just to keep a legacy forbidden-word rule.

## Review methods and this episode's placement

Each time, read back the actual script, storyboard, assets, and confirmed versions in the canvas, and check against four core principles:

| Core principle | Verification method | Issues to locate |
|---|---|---|
| R1 Real references | Match segment references item by item against real nodes in the asset canvas and adopted files | Invented IDs, misaligned reference order, visible key characters/scenes not bound |
| R2 Faithful script | Compare dialogue, events, and order item by item | Missing words, changed words, missing scenes, added events, turning suggestions into final text |
| R3 Visible and audible | Check picture action, sound sources, and performance details | Descriptions that cannot be executed, such as only "very sad/sets the mood" |
| R4 Correct state | Check against parent assets, current plot state, and adopted versions | Using a base state where a derived state applies, treating two states of the same person as two people |

Then check: scene-head characters, segment references, the seven-column structure of each shot; total shot and segment durations; speech capacity; continuous sound for long dialogue; in-scene presence and action progress; whether shot size/angle serves the information; whether image prompts omit key elements; whether lighting, unjustified music, or appearance conflicts with the scene image.

The legacy supervision document did not review missing base assets or the visual axis; that was a limitation of the legacy workflow's permissions and fields. This skill already includes base asset and spatial knowledge: gaps should be logged as production dependencies and returned to the corresponding stage, not invented; explicit spatial contradictions should be pointed out as usual. Do not delete or alter "gaze", proper nouns, original dialogue, or key plot light sources just because a search hits the single character for "light"/"shadow".

Write issue reports back into the episode canvas, containing at minimum "severity, scene/segment/shot number, actual original text or reference, impact, optional revision". List issues only, merging similar minor issues; a check with no issues does not mean the user has confirmed.

- Severe: broken fidelity, incorrect real reference, incompatibility with established capabilities, or dialogue capacity/action relationships that clearly cannot be executed.
- Medium: performance, long-dialogue splitting, rhythm, or confirmed spatial relationships affect understanding and need local correction.
- Minor: a usable plan exists, but repeated shot sizes, wording, or local formatting can be improved.

When the legacy A/B/C/D overview must be retained: A means no severe issues and at most 2 medium issues; B means no severe issues and at most 5 medium issues; C means 1–2 severe issues; D means at least 3 severe issues. No severe issues but more than 5 medium issues is a case the legacy table did not cover; report the scope that needs handling directly and do not force a grade. A score does not replace issue evidence or the user's decision.

In the director stage, write the emotional basis, spatial anchors, and proposed transitions into the "Director plan"; in the storyboard stage, write shot size/angle, timing, continuity, and issue conclusions into the "Storyboard table/Review record". There is no need to add a fixed number of knowledge nodes; update the existing corresponding notes for this episode.

## Legacy basis and migration

Based on v1.1.8 (cd3e7c4): production_skills/storyboard_table_techniques.md, production_skills/storyboard_prompt_techniques.md, production_execution_director_plan.md, production_execution_storyboard_table.md, production_execution_storyboard_panel.md, production_agent_supervision.md. Keep their executable techniques and adopt the later "scene → segment → shot" structure; the exceptions for one-time reading, no rereading, XML output, and supervision authority are not migrated to the current canvas workflow.
