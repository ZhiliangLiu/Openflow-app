# Event highlights

Only ranking of things that have already happened. Test: play it muted; within the first 3 seconds can you tell who won? If not, reorder the result bar; if you can tell but cannot explain causality between plays, re-cut the play groups. Vertical clips run 60–90 seconds; horizontal full-match highlights 3–8 minutes.

## Applies / does not apply

- Applies: single-match highlights, round and season recaps, individual player highlights, weekly event recaps; vertical short clips and horizontal full-match highlights.
- Does not apply: complete replays and tactical feature films; pre-match buildup → `eventPreview.md`; fan emotion → `fanSupport.md`; movement breakdown → `sportsTutorial.md`.
- The mainline is editing; when you only need editing and no generation at all, state the boundary per `../../sopRouting.md`.

## Must ask before starting

1. What is the result: the score, a comeback, an individual record? Write it in one sentence. — determines what goes in the first 3 seconds.
2. Who watches it: the team's fans, neutral viewers, or people who did not watch the match? — the three groups define "result" differently.
3. How many camera angles do you have, and is there on-site sound or commentary audio? — determines the editing and mixing method.
4. One piece, or "main film + clip group"? — determines the duration tier.

If there is no answer, use a vertical 60-second short version for neutral viewers. If the creative direction cannot be drawn out, offer two versions to choose from. State that defaults can be overridden.

## What makes it work

- Beats: Result bar → Reverse setup → Play group → Decider → Freeze ending. Result bar gives the score, win/loss or the most explosive ball with one caption card making clear who won; Reverse setup gives why it is worth watching (pre-match expectations, ranking gap, history); Play group arranges plays by causality; Decider gives the moment that decided the outcome as one complete play, not cut up; Freeze ending gives result, key data and next match. Result appears in the first 3 seconds (within the first 15 seconds for the long version).
- Hard constraints: plays have causality—why this ball happened, what it changed—because piling up goals is a material stream, not highlights. If too few highlight plays exist to build causality, make a single clip instead; if too many, split into "main film + clip group". Every play makes clear "what changed" so a muted viewer can follow the story.
- Pitfalls: only goals piled up so no one can tell who won → result bar upfront, re-arrange plays by causality; neutral viewers do not understand the background → one caption card in reverse setup; neutral viewers do not know who is who → show a name bar the first time a key player appears; the main subject runs out of frame in the vertical version → pan following the subject, not a hard center crop; music covers commentary → push music down during commentary; score bar does not match the actual score → take each play's score bar from the result list, not from memory; opening with the pre-match group photo → result bar first, so a muted viewer knows who won.
- Shared writing, prompt and sound rules follow [script and voice-over](../../methods/scriptsAndNarration.md), [prompt writing](../../methods/promptWriting.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- Do not generate match pictures, team crests, jerseys or players' faces because these are factual records and fabricated ones mislead fans. Slow motion uses the material's own speed change, not generated frame interpolation to create moments, because interpolation invents frames that did not happen.
- Generation only fills transitions, empty shots and data-bar backgrounds. Write pickup shots as transitions, empty shots or data-bar backgrounds with one delivery goal per sentence; insert pickups between plays, not inside actions, so the action stays continuous.
- Use on-site sound as the bed, let commentary raise the peaks and make music give way; layer commentary separately from on-site sound. Check score, time, player names and numbers word for word because one wrong digit breaks trust.
- The vertical and horizontal versions each stand on their own, not cropped from one another, because cropping cuts the subject out of frame.

## Assets and reference sheets

No character sheets are made; the assets are the result list (timecode, score, player, event type, every row aligned), a camera-priority table when multiple cameras exist (goals use the main camera, reactions cut to the audience and bench), separate commentary audio, fixed score-bar and data-bar templates, and a cover first frame using the result shot. Match footage, commentary and on-site sound are real material.
