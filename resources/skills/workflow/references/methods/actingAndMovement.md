# Performance and action

Read when there are people in the S4 image: how to write performance and action as executable instructions for the shot. Performance is not an emotional display; it is "what they want, what is in the way, and what they do about it", and the camera merely films that.

This stage method keeps the workflow checks. The standalone owners are `read_skill performance-direction` (expressions, gaze, dialogue reactions, emotional timing, beats, listening, group reactions) and `read_skill motion-design` (physically feasible movement, weight shifts, contact and transfer, occlusion, object and material motion). Load either directly when that dimension needs detailed direction; they are conditional, optional pointers and never require recursive reads. Dialogue content, voice identity, and camera position stay outside this method.

**When this layer is mandatory**: when the image has a face, hands, or a person standing (even only a pair of hands). Pure B-roll, pure environment inserts without people, and product close-ups may skip it.

## 1. The five pillars

Every scene and character needs all five: a transitive **objective** aimed at a specific opponent; an **obstacle and stakes** that make failure cost something; a **tactic** verb to switch when one fails; 2–4 visible **beats**; and **subtext** between the objective and the spoken line. If a pillar is missing, the performance collapses; "he feels guilty" cannot be acted, while "make him put the money back on the table" can. For the fault questions and table, load `read_skill performance-direction` when needed.

## 2. Tactics and beats

Playing one tactic to the end is flat. Switch tactics when a tactic fails; each switch is a beat. A beat ends at objective achieved, tactic failed, new information, or power shift, and lands as a pause, postural change, speech-rate change, or gaze shift. Avoid both no behavioral change over a long stretch and random changes every two seconds. Load `read_skill performance-direction` for the beat-ending table and dialogue timing markers.

## 3. Subtext

Subtext leaks by saying the false line while chasing the real objective. Pick at least two markers: a question that is not a question, asking the same thing twice, abruptly changing the subject, an ill-timed joke covering vulnerability, or an overly short answer. Run the fill-in test: "The line says ____, but what the character wants is ____"; the blanks must differ. Detailed markers are in `read_skill performance-direction`.

## 4. Listening

Performance lives between lines. Write the four markers: reaction after the other person starts speaking and before the line ends; visible thought pause before answering; assessment beat after news lands; contagion from the opponent. Non-speaking characters have "lips still, only breathing and blinking" plus a visible micro-event. Load `read_skill performance-direction` for usable wording and dialogue-mix boundaries.

## 5. Body and eyes

Body comes before psychology: write weight, rhythm, openness, and breathing; give each person one hand task with a concrete contact object; in one shot use at most one primary and one secondary hand action; confirm fixed items such as a ring or wound once rather than repeating them. Status is made through posture, pace, gaze, space, and permission, not declared. Write specific eyes with micro-saccades, state-dependent blink rate, catchlight, controlled stillness, eye lead over head, and a gaze path start -> route -> landing point. Choose camera gaze or off-screen gaze once per shot. The tighter the shot, the less movement. Full rules and tables live in `read_skill performance-direction`.

## 6. Turning emotion into actable instructions

Map every emotion word to a body part, order, and degree; replace abstract words with at least two physical items, at least one naming the eyes or eyelids. Give expressions a temporal structure: starting state -> trigger point -> second state -> ending posture, where the trigger is an on-screen or soundtrack event. Write action as type + amplitude + speed; write movement direction and facing before and after; give non-speaking characters at least one line of body instruction. Realistic short drama uses a narrow frame and dense close-quarters action; non-realistic comic drama reduces fussy micro-actions and emphasizes clear wind-up/explosion/hold poses without changing locked proportions. Keep performance, body mechanics, and camera as separate tracks.

Detailed expression wording, style-scale notes, and examples belong to `read_skill performance-direction`; weight, contact, and movement mechanics belong to `read_skill motion-design`. Write prompt wording in the project content language and keep dialogue in its original language.

## 7. Character profile

Write a performance profile for recurring characters: 150–220 characters or the concise equivalent in the project language, one paragraph, written once and rewritten for each scene's situation. Include observable behavior, voice breaks, habits with triggers, a named gait with weight/rhythm/footfall, at least one "but when..." turn, and one optional softening object; leave out clothing, camera, and color. Rewrite with the five scene conversions rather than pasting the profile. The profile template and full eight writing rules are in `read_skill performance-direction`.

## 8. Group scenes

Reactions arrive in waves: one person understands first, a second half a beat later, a third does not understand. Show the face that saw each event. When a threat appears, let the group stop. Give movement a motive (approach escalates, turning away hides, standing seizes dominance, sitting during conflict can counter power, stopping at a doorway marks a decision). Degradation accumulates for worn-down characters across scenes. Full notes are in `read_skill performance-direction`.

## 9. How to judge "fake acting"

Name the symptom first and fix one thing at a time; do not write "feels fake". Use the symptom/cause/fix table in `read_skill performance-direction`, including the release scoring guide (≤2 means rewrite; aim for ≥4 on the main shot). If the text self-check passes but the result is still off, record it as generation bias rather than rewriting story facts; follow `generationAndRevision` (`workflow` reference `references/methods/generationAndRevision.md`) for triage and stop-loss.

## 10. Mechanics of motion

Every displacement states who applies force, who receives it, and the reaction, and names at least one geometric contact point: where the hand is, where a foot lands, where an object rests. Write the mechanism chain with no missing link (walking heel contact, weight transfer, hips, forefoot push-off, settle; carrying arms bearing weight and wrists rotating; ground contact for running). For contact, carry, or impact, write the five stages in order: before-contact wind-up, contact point, deformation, reaction, aftermath. Write states, not vague transitions; divide action into time blocks of one action each; keep total action within duration and declare speed changes. Cloth and hair lag half a beat and settle. Name where an occluded hand or object is and its exit pose. Use `read_skill motion-design` for the full chains, support and balance rules, handover shared-support contact, occlusion states, and worked cup example.

## 11. Physics: write behavior material by material

A physics block is a series of behavior sentences per material, not "realistic gravity": write wet and dry separately, one line for each contact type, and mechanism sentences rather than impressions. Cover the materials that appear (wet/dry fabric and hair, water, metal, wood, sole-ground, hand-object, body-furniture, upright cup and liquid) and let consequences carry into the next shot. Impact feel (brief white flash, freeze, shake, attacking limb compression, receiver fold) is only for action and fights; aerial layering is only for large exteriors. Full material behavior tables, examples, and checks are in `read_skill motion-design`.
