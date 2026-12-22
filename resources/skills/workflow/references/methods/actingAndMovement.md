# Performance and action

Read when there are people in the S4 image: how to write performance and action as executable instructions for the shot. Performance is what they want, what is in the way, and what they do about it; the camera merely films it.

Workflow checks live here; craft is owned by skill `shot-craft` and defect diagnosis by skill `visual-review`. Load either directly when detailed direction is needed; pointers are conditional. Dialogue content, voice identity, and camera position stay outside this method.

**When this layer is mandatory**: when the image has a face, hands, or a person standing. Pure B-roll, environment inserts without people, and product close-ups may skip it. Blocking facts and distance constraints live in `references/methods/shotDesign.md` section 6; a distance change equals a beat change.

## 1. The five pillars

Every scene and character needs a transitive **objective** aimed at a specific opponent, **obstacle and stakes**, a **tactic** verb, 2–4 visible **beats**, and **subtext** between objective and line; "he feels guilty" cannot be acted, "make him put the money back on the table" can. Fix a missing pillar before drafting; craft is in skill `shot-craft`.

## 2. Tactics and beats

Each tactic switch is a beat ending at objective achieved, tactic failed, new information, or power shift, landing as a pause, postural change, speech-rate change, or gaze shift. Avoid long stretches without change and changes every couple of seconds. Reaction timing is in skill `shot-craft`.

## 3. Subtext

The line says ____, but what the character wants is ____; the blanks must differ. Markers are in skill `shot-craft`.

## 4. Listening

React after the other person starts speaking and before the line ends; fit markers to line length, shot duration, and genre. Non-speaking characters get "lips still, only breathing and blinking" plus a visible micro-event. Reaction wording is in skill `shot-craft`; dialogue mix in `references/methods/sound.md`.

## 5. Body and eyes

One concrete hand task per person, at most one primary and one secondary hand action per shot, and fixed items such as a ring or wound confirmed once. Write gaze path start → route → landing; choose camera or off-screen gaze once per shot. Full rules are in skill `shot-craft`.

## 6. Turning emotion into actable instructions

Map each emotion word to a body part, order, and degree, at least one naming the eyes or eyelids; give expressions start → trigger → second state → ending posture with an on-screen or soundtrack trigger. Write action as type + amplitude + speed, facing before and after, and body instruction for non-speaking characters. Realistic short drama uses a narrow frame and close-quarters action; comic drama drops fussy micro-actions for clear wind-up/explosion/hold poses without changing locked proportions. Keep performance, body mechanics, and camera separate; write prompt wording in the language the model's format file sets, otherwise the project language, and dialogue in its original language. Craft detail is in skill `shot-craft`.

## 7. Character profile

Write a performance profile for recurring characters once, then rewrite it for each scene's situation rather than pasting it. Elements are in skill `shot-craft`.

## 8. Group scenes

Stagger reactions: one person understands first, a second half a beat later, a third not at all. Show the face that saw each event. Give movement a motive (approach escalates, turning away hides, standing seizes dominance, stopping at a doorway marks a decision). Degradation accumulates across scenes. Full notes are in skill `shot-craft`.

## 9. How to judge "fake acting"

Treat a performance as failing if any visible defect appears: pushed or cue-waiting expression with no trigger; dead eyes or gaze with no landing; body resting while the face acts; reaction missing before the line ends; a non-speaking character moving lips or frozen in a pose; hands with no task or more than one primary/secondary action; an emotion word with no body part, order, or degree; synchronized group reactions. Fix one named defect at a time; do not write "feels fake". If the text self-check passes but the result is still off, record generation bias rather than rewriting story facts; inspect with skill `visual-review` and follow `references/methods/generationAndRevision.md` for triage and stop-loss.

## 10. Mechanics of motion

Every displacement states who applies force, who receives it, the reaction, and one geometric contact point; divide action into time blocks of one action each, keep total action within duration, and declare speed changes. Write states, not vague transitions; cloth and hair lag half a beat and settle; name where an occluded hand or object is and its exit pose. Force, contact, support, and occlusion rules are in skill `shot-craft`.

## 11. Physics: write behavior material by material

Write a physics block as behavior sentences per material, not "realistic gravity": wet and dry separately, one line per contact type, mechanism rather than impressions. Cover only materials and contacts that appear, condition on rigidity, thickness, load, and genre, and carry consequences into the next shot. A heavy metal pot or solid table does not bend because it is listed; thin metal, light wood joints, upholstery, or a light chair may flex. Impact feel fits only action, fight, or stylized shots where genre supports it; aerial layering only for large exteriors. Do not invent animal gaits; approximate animals and crowds with causality, weight, and contact. Material and impact rules are in skill `shot-craft`.
