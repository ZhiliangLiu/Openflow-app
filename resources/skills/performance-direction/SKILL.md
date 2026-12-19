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

Direct expressions, gaze, listening, dialogue reactions, emotional timing and group behavior for shots with people. Performance is what a character wants, what blocks them, and what they visibly do about it; the camera merely films it. Owns performance direction. Physical weight, contact and object mechanics belong to `motion-design`; camera position and movement to `cinematography`/`shot-continuity`; blocking paths and eyeline geometry to `character-blocking`; voice timbre and dialogue format/mix to the sound method and model format rules.

## Read before drafting

- Read the relevant script, storyboard, previous events, current and next beats, and last relevant appearances even if nonadjacent; recover earlier events, costume/injury states, flashbacks or approved changes with `narrative-continuity`.
- Write in the project content language. Keep dialogue lines verbatim in their original language and let the chosen model format own speaker labels and timing syntax; use `video-prompting` when that layer is in scope.
- Inspect an adopted opening image or previous clip's actual gaze, expression and hand state with `view_reference` (address rules in `video-analysis`), then start from what is visible rather than contradicting the opening frame. Viewing is read-only and separate from binding or generation; any generation or retry needs explicit compute authorization, and visual inspection is never claimed from text or metadata.
- Translate every emotion word into observable body actions before writing the prompt. If an expression cannot map to a body part and timing event, it is not directed yet.

## Directing performance

- **Objective, obstacle, tactic, beat and subtext.** Give the character a transitive objective aimed at a specific person, an obstacle and stakes; switch tactics when one fails; make each beat end in a visible change (pause, postural change, speech-rate change, gaze shift) caused by a specific event. Keep the spoken line and the want distinct; subtext lives in the gap between them and can leak through a question that is not a question, asking the same thing twice, an abrupt subject change, an ill-timed joke, or an overly short answer. Do not play one tactic all scene or add uncaused changes.
- **Listen and react.** The key reaction lands after the other person starts speaking and before the line ends; reacting only after the line finishes produces a dead face. Fit reaction markers to line length, shot duration and genre instead of cramming every option into every line. Non-speaking characters are not statues: write lips still with breathing/blinking and at least one visible micro-event or reaction. In a dialogue block state who speaks in which window and that others keep lips still.
- **Body, hands and eyes.** Give each person a contact-object hand task; a gesture that illustrates a word is weaker than one that precedes or contradicts the thought, and the heaviest word can land when the task stops. Keep one primary hand action per shot. Status is shown through movement, gaze, space and handling, not declared. Write specific eye behavior — micro-saccades toward the attended target, blink rate changing with state, catchlight, controlled stillness — and a gaze path start → route → landing point (person, off-screen left/right, object or camera); one convention per shot. Eyes arrive at the target before the head; the tighter the shot, the less movement.
- **Turn emotion into temporal instruction.** Map every emotion to at least two physical items, at least one naming eyes or eyelids, and order the changes. Give an expression the structure starting state → trigger point → second state → ending posture; the trigger must be an event in image or soundtrack (glass rising, eye contact, line landing), not "she thought of something". Write action as type + amplitude + speed, with direction and facing before and after; keep body mechanics with `motion-design`.
- **Recurring profile.** Write one performance profile of 150–220 characters (or the concise equivalent in the project language) for a recurring character — posture and experience, inner drive, how the voice breaks, triggered habits under pressure and when the mask cracks, gait/weight/rhythm, and one optional thing that softens the face. Rewrite it for each scene instead of pasting it, keeping the fixed voice block word for word; omit clothing, camera and colour.
- **Groups.** Stagger reactions in waves at different intensities rather than synchronizing everyone; show the face that saw an event; movement carries motive; carry aftermath and wear across scenes.

## Judge and release

**Score** 0 mannequin (lines read, no behavior), 1 reciter (instructed emotion), 2 diligent (objective guessable, one tactic, late reactions, empty pauses), 3 craftsman (objective and beats hold, listens, lacks subtext and unexpected choices), 4 living person (continuous behavior, contrasting tactics, subtext separate from the line, reaction before the line, one unexpected true choice), 5 magnet (two truths performed at once). **≤2 means rewrite; aim for ≥4 on the main shot.** Symptoms are in Pitfalls below; fix the source layer rather than intensifying dialogue.

## Pitfalls

Abstract emotion words with no body part or timing event; giving the character the ending emotion from the first frame; listener reaction only after the speaker's line or blank non-speaking characters; one tactic all scene or uncaused behavior changes; hands illustrating every word, no hand task or many simultaneous gestures; dead eyes with no gaze path, blink change or target attention; changing the fixed voice block to show emotion; synchronized group reactions or reset posture/aftermath; mixing camera movement into performance; contradicting the actual opening frame's visible gaze or expression without an event.
