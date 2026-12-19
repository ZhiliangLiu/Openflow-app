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

- Read the relevant script, storyboard, previous events, current and next beats, and the last relevant appearances even if nonadjacent. When earlier events, costume/injury states, flashbacks, or approved changes matter, recover them with `read_skill narrative-continuity`.
- Write in the project content language. Keep dialogue lines verbatim in their original language and let the chosen model format own speaker labels and timing syntax; for exact format rules load `read_skill video-prompting` conditionally.
- If an adopted opening image or previous clip exists, inspect its actual gaze, expression, and hand state (the inspection interface is described in video-analysis; pass `canvas` for local nodes). Start the new performance from what is visible there rather than contradicting the opening frame. Viewing is read-only and separate from binding media to generation; no cache, new protocol, UI control, generation, or retry is created by viewing, and any generation or retry still needs explicit compute authorization. Never claim visual inspection from text or metadata.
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

- Playing one tactic to the end is flat. Switch tactics when a tactic fails; the switch is the beat. A beat ends at objective achieved, tactic failed, new information, or power shift, and lands visibly as a pause, postural change, speech-rate change, or gaze shift.
- No behavioral change across a long stretch is flat; random changes every two seconds have no causality. Aim for 2–4 motivated beats per scene or shot as duration allows.
- Subtext leaks through "saying the false line while chasing the real objective." Pick at least two markers: a question that is not a question, asking the same thing twice, abruptly changing the subject, an ill-timed joke covering vulnerability, or an overly short answer ("Fine." "Of course.").
- Run the fill-in test: "The line says ____, but what the character wants is ____." The blanks must differ. Keep dialogue choice and subtext distinct from voice identity.

## Listening and dialogue reactions

Performance lives between the lines. Write all four markers when dialogue is present:

- **Reaction before the line ends:** before the other person finishes speaking, the face or eyes have already answered. Land the reaction after the other person starts and before the line ends; reacting only after the line finishes produces a dead face.
- **Thought before word:** a visible pause before answering, showing the decision.
- **Moment of assessment:** after news lands, a brief stop with unfocusing gaze, throat movement, or breath before speech.
- **Contagion:** the opponent's intensity shifts the listener's behavior, such as lowering the voice rather than matching a shout.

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
- Write action as type + amplitude + speed: small is restrained, large is explosive; slow lets the audience read detail, fast conveys energy or panic. State movement direction and facing before and after; keep body mechanics in motion-design.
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

Write only observable behavior, not "he is nervous"; give each habit a trigger; break the gait into weight, stride, torso, and head; include at least one "but when..." turn; include one softening object; omit clothing, camera, and color from the profile. Rewrite for each scene with five conversions: transfer gait energy if the situation does not fit (a pacer becomes an anxious slight sway), keep the habit's trigger and change its shell, re-aim the eyes at this scene's objective, make the beat a visible event, and keep the voice block identical word for word. A soft-spoken line belongs in performance timing, not in the fixed voice identity block.

## Group scenes

- Stagger reactions: one person understands first, a second half a beat later, a third does not understand. Never synchronize everyone's reaction at the same amplitude.
- After every event, show the face that saw it. When a threat lands, have everyone stop; the contrast from noise to stillness is the punctuation.
- Movement carries motive: moving closer escalates, turning away shows contempt or hiding, standing while others sit seizes dominance, sitting during conflict can show counterintuitive power, stopping at a doorway marks a decision.
- Degradation accumulates for worn-down characters across scenes; do not reset their posture or reactions between scenes.

## Example: cup handover and spoken reassurance

Fictional `episode01`, cafe. `keyframe07#image` is the adopted opening still showing Alice (`alice/winter`, screen left) with her right hand on the cup handle and Bob (screen right) with his left palm under the base. Current beat: Alice wants Bob to accept the cup without feeling indebted; Bob is politely hesitating.

- **Pillars:** objective — make Bob accept the cup without offering to reciprocate; obstacle — his polite refusal; tactic — a small reassuring smile, switching to a brief firm nod when he takes the weight; beat 1 — polite smile while both hands share support, beat 2 — shoulders ease and her fingers release after his palm takes the load; subtext — she says "It's fine" while her eyes check that his grip is secure.
- **Listen and react:** while Bob begins "You really don't have to—", Alice's gaze is already on his left hand, then lifts to his eyes before his line ends. Trigger at his palm accepting weight: her eyes drop to the hand first, chin follows half a beat later, she blinks once, and the smile tightens then returns. At his finish she exhales, her right hand opens and withdraws, and she nods once, lips closed until her own short line.
- **Body and timing:** small amplitude, slow rhythm; her right hand's release is one primary hand task, the cup contact itself is planned in motion-design; gaze path start on Bob's face, route to his hand, landing back on his eyes. Camera stays fixed and is tracked separately. Any prompt wording is written in the project content language; the line stays in its original language.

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

## Checks

- [ ] Objective is transitive; obstacle, tactic, 2–4 visible beats, and subtext are written or clearly implied.
- [ ] Dialogue reactions start before the other line ends; non-speaking characters have lips still, breathing/blinking, and one visible behavior.
- [ ] Every emotion word maps to ordered body parts, at least one involving eyes or eyelids, with starting state -> trigger -> second state -> ending posture.
- [ ] Gaze has start -> route -> landing point; blink/eye state changes at beat changes; shot tightness matches movement amount.
- [ ] Each character has one concrete hand task; group reactions are staggered; status and aftermath carry naturally.
- [ ] Recurring profile is written once and rewritten for this scene; voice block is unchanged.
- [ ] Performance, motion mechanics, and camera are separate tracks; actual opening expression is respected; prompt language follows the project and dialogue keeps its original language.
