---
name: performance-direction
description: 'Direct expressions, gaze, dialogue reactions and emotional timing.'
metadata:
  version: "1.0.0"
  displayName: Performance direction
  author: Openflow
---

# Performance Direction

## Scope

Direct expressions, gaze, listening, dialogue reactions, emotional timing, and group behavior for shots with people. Performance is what a character wants, what blocks them, and what they visibly do about it; the camera merely films it. This module owns performance direction. Physical weight, contact, and object mechanics belong to motion-design; camera position and movement to cinematography and shot-continuity; blocking paths and eyeline geometry to character-blocking; voice timbre and dialogue format/mix to the sound method and model format rules.

## Read before drafting

- Read the relevant script, storyboard, previous events, current and next beats, and the last relevant appearances even if nonadjacent. When earlier events, costume/injury states, flashbacks, or approved changes matter, recover them with the `narrative-continuity` skill.
- Write in the project content language. Keep dialogue lines verbatim in their original language and let the chosen model format own speaker labels and timing syntax; for exact format rules use the `video-prompting` skill when that layer is in scope.
- If an adopted opening image or previous clip exists, inspect its actual gaze, expression, and hand state with `view_reference` (1–8 unbraced addresses; pass `canvas` for local nodes; reuse labelled images already current in context and request only missing, stale, or ambiguous frames). Start the new performance from what is visible there rather than contradicting the opening frame. Viewing is read-only and separate from binding media to generation; any generation or retry still needs explicit compute authorization. Never claim visual inspection from text or metadata.
- Translate every emotion word into observable body actions before writing the prompt. If an expression cannot map to a body part or timing event, it is not directed yet.

## Five pillars

| Pillar | In one sentence | Must answer |
|---|---|---|
| Objective | A transitive verb aimed at a specific opponent | What do I want them to do? |
| Obstacle and stakes | An external opponent, time, or inner resistance | What is lost if I fail, and why does that frighten me? |
| Tactic | Press, coax, humiliate, beg, provoke, bargain, threaten, stall | Which move do I switch to when this one fails? |
| Beat | A stretch of time pursuing one thing one way | Where are 2–4 visible changes in behavior? |
| Subtext | The gap between the objective and the spoken line | Where does what is said differ from what is wanted? |

The objective must be transitive: "make him put the money back on the table" can be played; "feels guilty" cannot. Stakes shape shot tightness: greater fear can justify a closer frame, but the camera choice stays a separate track.

## Tactics, beats, and subtext

Playing one tactic to the end is flat. Switch tactics when a tactic fails; the switch is the beat. A beat ends in four places, and each ending lands visibly as a pause, postural change, speech-rate change, or gaze shift:

| Ends at | What the next beat becomes |
|---|---|
| Objective achieved | A new objective, or move into the next scene |
| Tactic fails | A different tactic verb (most common) |
| New information arrives | The objective stays the same, but leverage or risk changes |
| Power shifts | Who has the upper hand changes; body and distance change first |

- No behavioral change across a long stretch is flat; random changes every couple of seconds have no causality. Aim for 2–4 motivated beats per scene or shot as duration allows.
- Subtext leaks through "saying the false line while chasing the real objective." Pick at least two markers: a question that is not a question, asking the same thing twice, abruptly changing the subject, an ill-timed joke covering vulnerability, or an overly short answer ("Fine." "Of course.").
- Run the fill-in test: "The line says ____, but what the character wants is ____." The blanks must differ. Keep dialogue choice and subtext distinct from voice identity.

## Listening and dialogue reactions

Performance lives between the lines. Dialogue reactions are a menu, not a four-item checklist for every line: fit the markers to the line length, shot duration, and genre. A reaction before the line ends is the core default; the other markers land when the beat has room for them.

| Marker | Directly usable wording |
|---|---|
| Reaction before the line ends | Before he finishes speaking, her face has already answered. |
| Thought before word | Before answering there is a visible pause—he is deciding what to say. |
| The moment of assessment | After the news lands she stops briefly: her gaze unfocuses, her throat moves, and only then does she speak. |
| Contagion from the opponent | He shouts, and she lowers her voice even further. |

The reaction lands **after the other person starts speaking and before the line ends**; reacting only after the line finishes produces a dead face. In a very short line or tight time slice, one early eye or breath response beats cramming all four markers.

Non-speaking characters are not statues: write "lips still, only breathing and blinking" and give them at least one visible micro-event or reaction. In a dialogue block, state who speaks in which window and that others keep their lips still.

## Body, hands, and eyes

The body comes before psychology; write four parameters:

| Parameter | High or fast | Low or slow |
|---|---|---|
| Weight | Chest and chin forward: confidence, aggression | Shoulders slumped: exhaustion, fear, submission |
| Rhythm | Fast and choppy: nervousness, excitement | Slow and economical: control, threat |
| Openness | Shoulders open, palms spread | Arms crossed, head lowered |
| Breathing | High and fast: panic | Low and slow: control; held breath is held emotion |

- Give every person one **hand task** with a contact object: "fingers rubbing the rim of the cup" passes; "hands moving" fails. The heaviest word can land when the hand task stops. In one shot, at most one primary hand action and one secondary action; confirm fixed items such as a ring or wound once at the end rather than repeating them.
- **Status is made, not declared.** High status: steady head, slow movement, long gaze, pause before answering, taking space, handling others' things. Low status: busy and flustered, touching face or hair, fragmented speech, apologetic smiling, asking permission with the eyes. Show a break in status when it matters.
- **Write specific eyes** so they do not look dead: micro-saccades toward the attended person or object; blink rate changing with state; a wet catchlight; controlled stillness with sparse, deliberate blinking; eyes arriving at the target half a beat before the head; blink rate, gaze stability, and eye warmth changing together at a beat change.
- Write gaze as a three-part path: **start -> route -> landing point** (off-screen left, off-screen right, a person, or the camera). In one shot choose either looking at the camera or looking off-screen, not both. The tighter the shot, the less movement: an extreme close-up has mainly eyes and thought.

## Turning emotion into actable instructions

- Map every emotion word to a body part (eyelids, mouth corners, jaw, Adam's apple, shoulder line, breathing, fingers) and order the changes. Replace abstract words with at least two physical items, at least one naming the eyes or eyelids.
- Give expressions a temporal structure: **starting state -> trigger point -> second state -> ending posture**. The trigger must be an event in the image or soundtrack (a glass rising, eye contact, a line landing), not "she thought of something."

  Example: calm, eyelids half lowered; she raises the wine glass to her lips but does not drink, and the right corner of her mouth rises slowly before the left into a restrained smile; then her gaze passes beyond the camera, the smile fades, and she settles into a still, waiting posture.

- Write action as type + amplitude + speed: small is restrained, large is explosive; slow lets the audience read detail, fast conveys energy or panic. State movement direction and facing before and after; keep body mechanics in the `motion-design` skill.
- Keep body mechanics and performance as separate tracks: motion-design plans weight shifts, contact, and object motion; this module plans expression, gaze, listening, and reaction timing. Keep camera motion a third track.
- Realistic short drama uses a narrow frame and dense rhythm: externalize conflict through subtle eye changes plus close-quarters strong actions (setting a paper down hard, stepping back, a raised hand stopping mid-air) and avoid width-consuming pacing. Non-realistic comic drama reduces everyday fussy micro-actions and emphasizes clear wind-up/explosion/hold silhouettes and reactions amplified one notch while preserving weight, distance, gaze causality, and locked head-to-body proportions.

## Recurring character profile

Write a performance profile once for recurring characters, 150–220 characters or the concise equivalent in the project language, then rewrite it for each scene's situation rather than pasting it:

```text
[Name], [age, build, posture that records experience]. [One-sentence inner drive explaining why the body moves this way].
How the voice breaks: [how the voice changes as emotion rises].
Habits: [signature micro-action + trigger]; [under pressure + trigger]; [cover: how they hide feeling]; [the mask, and when it cracks].
Gait: [named walk with weight, rhythm, footfall].
But when [emotional trigger], [how posture, gait, and face change].
[Optional: the one person or thing that softens the face].
```

Write only observable behavior, not "he is nervous"; give each habit a trigger; name the gait and break it into weight, stride, torso, and head; let the physique carry experience; include at least one "but when..." turn; include one optional softening object; omit clothing, camera, and color from the profile. Rewrite for each scene with five conversions: transfer gait energy if the situation does not fit (a pacer becomes an anxious slight sway), keep the habit's trigger and change its shell, re-aim the eyes at this scene's objective, make the beat a visible event, and keep the voice block identical word for word. A soft-spoken line belongs in performance timing, not in the fixed voice identity block.

## Group scenes

- Stagger reactions: one person understands first, a second half a beat later, a third does not understand. Never synchronize everyone's reaction at the same amplitude.
- After every event, show the face that saw it. When a threat lands, have everyone stop; the contrast from noise to stillness is the punctuation.
- Movement carries motive: moving closer escalates, turning away shows contempt or hiding, standing while others sit seizes dominance, sitting during conflict can show counterintuitive power, stopping at a doorway marks a decision.
- Degradation accumulates for worn-down characters across scenes; do not reset their posture or reactions between scenes.

## How to judge "fake acting"

When watching the cut, number the symptom first; do not write "feels fake". Look up the fix in the table and fix one thing at a time.

| Symptom | Cause | Fix |
|---|---|---|
| The face directly "does" the emotion | Emotion treated as the performance objective | Take the face out of the task, write the objective, give the hands a task |
| Acting the ending from the first second | The character is written as knowing the ending | Write only what they know at this moment |
| A blank face while the other speaks | The reaction is not early | Land the reaction after the other starts speaking and before the line ends |
| One color for the whole scene | A single tactic | Mark beats and switch to a new tactic verb each beat |
| Hands open wide the moment "big" is said | Gesture illustrates the line | Gesture before the thought, opposite to the line, or absent |
| Tears or rage without buildup | Emotion has no cost or ladder | Build a ladder from restraint to breaking |
| A thug with a dancer's posture | Posture not derived from experience | Define weight, rhythm, and wear first |
| A street character speaks in formal prose | Language has no impurities of identity | Interrupt, swallow endings, repeat |
| Squinting, slow head turn, threatening pause | Threat performed as ritual | Make threat everyday; violence has no overture |
| Everyone reacts at the same time and amplitude | Background performers treated as one switch | Reactions in waves, at different intensities |
| Nothing happens in the silence | No event installed in the silence | Fill it with assessment or a hand task; if you cannot, cut it |
| Immediate recovery after a strong event | State treated as a switch | State has inertia; carry the aftermath into the next beat |
| Performance winking at the audience | The actor does not believe the situation | Fully believe; play comedy as drama |
| A face full of micro-actions in an extreme close-up | Big action used to fill a small frame | The tighter the frame, the less movement |
| Staring, no blinking, dry eyes | The eyes have no micro-behavior | Write the eye rules above |
| Writing "nobody moves" yields a freeze frame | No filmable micro-event | Add one visible micro-event per still stretch that fits the beat duration |

For release, look at two tiers: **≤ 2 points means rewrite; aim for ≥ 4 points on the main shot**.

| Score | State | Criterion |
|---|---|---|
| 0 | Mannequin | Lines are read, but there is no behavior |
| 1 | Reciter | Instructed emotion, a body that illustrates it |
| 2 | Diligent | The objective can be guessed, but there is only one tactic, reactions are late, pauses are empty |
| 3 | Craftsman | Objective and beats hold, listens to the opponent; lacks subtext and unexpected choices |
| 4 | Living person | Continuous behavior, contrasting tactics, subtext separate from the line, reaction before the line, at least one unexpected but true choice |
| 5 | Magnet | Everything in 4, and two truths performed at once (apologizing while defending) |

## Example: cup handover and spoken reassurance

Fictional `episode01`, cafe. `keyframe07#image` is the adopted opening still: a fixed medium two-shot with Alice (`alice/winter`, screen left) and Bob (screen right) at a cafe table with their hands on a single upright cup; Alice's right hand grips the handle, Bob's left palm is already flat under the base in shared contact, both gaze at the cup, and overcast daylight falls from frame left. Current beat: Alice wants Bob to accept the cup without feeling indebted; Bob is politely hesitating.

- **Pillars:** objective — make Bob accept the cup without offering to reciprocate; obstacle — his polite refusal; tactic — a small reassuring smile, switching to a brief firm nod when he takes the weight; beat 1 — polite smile while both hands share support, beat 2 — shoulders ease and her fingers release after his palm takes the load; subtext — she says "It's fine" while her eyes check that his grip is secure.
- **Listen and react:** while Bob begins "You really don't have to—", Alice's gaze is already on his left hand, then lifts to his eyes before his line ends. Trigger at his palm accepting weight: her eyes drop to the hand first, chin follows half a beat later, she blinks once, and the smile tightens then returns. At his finish she exhales, her right hand opens and withdraws back toward herself on screen left, and she nods once, lips closed until her own short line.
- **Body and timing:** small amplitude, slow rhythm; her right hand's release is one primary hand task, the cup contact itself is planned with the `motion-design` skill; gaze path start on Bob's face, route to his hand, landing back on his eyes. Camera stays fixed on the fixed medium two-shot and is tracked separately. Any prompt wording is written in the project content language; the line stays in its original language.

## Pitfalls

- Writing abstract emotion words without mapping them to a body part and a timing event.
- Giving the character the ending emotion from the first frame instead of showing the trigger.
- Starting the listener's reaction only after the speaker's line finishes, or leaving a non-speaking character blank.
- One tactic for the whole scene, or random behavior changes with no beat causality.
- Hands that illustrate every word, no hand task, or many simultaneous gestures.
- Dead eyes with no gaze path, no blink change, and no target attention.
- Changing the fixed voice block to show emotion instead of writing performance timing.
- Synchronizing a group's reactions, or resetting posture/aftermath between scenes.
- Mixing camera movement into the performance instruction, or using camera motion to hide missing reactions.
- Contradicting the actual opening frame's visible gaze or expression without an event.
- Treating all four dialogue reaction markers as mandatory for every line regardless of line length, shot duration, or genre.

## Checks

- [ ] Objective is transitive; obstacle, tactic, 2–4 visible beats, and subtext are written or clearly implied.
- [ ] Dialogue reactions fit the line and screen time, with the key reaction starting before the other line ends; non-speaking characters have lips still, breathing/blinking, and one visible behavior.
- [ ] Every emotion word maps to ordered body parts, at least one involving eyes or eyelids, with starting state -> trigger -> second state -> ending posture.
- [ ] Gaze has start -> route -> landing point; blink/eye state changes at beat changes; shot tightness matches movement amount.
- [ ] Each character has one concrete hand task; group reactions are staggered; status and aftermath carry naturally.
- [ ] Recurring profile is written once and rewritten for this scene; voice block is unchanged.
- [ ] Performance, motion mechanics, and camera are separate tracks; actual opening expression is respected; prompt language follows the project and dialogue keeps its original language.
