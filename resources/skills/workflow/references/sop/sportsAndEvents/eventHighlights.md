# Event highlights

Only **ranking of things that have already happened**. Criterion: play it muted, and within the first 3 seconds can you tell who won? If not, reorder the result bar; if you can tell, but cannot explain causality between the plays, re-cut the play groups.

## 1. Applicable / not applicable

- Applicable: single-match highlights, round and season recaps, individual player highlights, weekly event recaps; vertical clips 60–90 seconds, full-match horizontal highlights 3–8 minutes.
- Not applicable: complete replays and tactical feature films; pre-match buildup → `eventPreview.md`; fan emotion → `fanSupport.md`; movement breakdown → `sportsTutorial.md`.
- The mainline is editing; when you only need editing and no generation at all, state the boundary per section 1 of `sopRouting.md`.

## 2. Must-ask before starting

One at a time.

1. What is the result: the score, a comeback, an individual record? Write it in one sentence. — Determines what goes in the first 3 seconds.
2. Who watches it: the team's fans, neutral viewers, or people who did not watch the match? — The three groups define "result" differently.
3. How many camera angles do you have, and is there on-site sound or commentary audio? — Determines the editing and mixing method.
4. One piece, or "main film + clip group"? — Determines the duration tier.

If they cannot answer, settle conservative values: vertical 60-second short version, for neutral viewers, and state that this can be overturned.

## 3. Specifications

| Item | Short version (vertical clip) | Long version (full-match horizontal) |
|---|---|---|
| Duration | 60–90 seconds | 3–8 minutes |
| Result appears | First 3 seconds | First 15 seconds |
| Play count | 3–6, each 8–12 seconds | 9–24, each 8–12 seconds |
| Cutting rhythm | Within a play, cut every 2–3 seconds; scoring shots 8–10 seconds | Same as the short version |

## 4. Structure

Short version 60 seconds, long version 5 minutes, two baselines:

| Segment | Short version | Long version | Proportion | What this segment must accomplish |
|---|---|---|---|---|
| Result bar | 0–3 seconds | 0–15 seconds | 0–5% | The score, win or loss, or the most explosive ball; one caption card makes clear who won |
| Reverse setup | 3–9 seconds | 15–45 seconds | 5–15% | Why it is worth watching: pre-match expectations, ranking gap, history between the sides |
| Play group | 9–45 seconds | 45–225 seconds | 15–75% | 4 plays in the short version, 15 in the long version, arranged by causality |
| Decider | 45–54 seconds | 225–270 seconds | 75–90% | The moment that decided the outcome; give one complete play, do not cut it up |
| Freeze ending | 54–60 seconds | 270–300 seconds | 90–100% | Result, key data, next match |

When the short version is extended to 90 seconds, the seconds for the result bar, reverse setup, decider and ending stay the same, and everything extra goes to the play group. With fewer than 3 highlight plays, do not make highlights; make a single clip instead; with more than 24, split into "main film + clip group". Plays must have causality: why this ball happened, what it changed — piling up goals is a material stream, not highlights.

## 5. Asset list

| Asset | Needed | Qualification standard |
|---|---|---|
| Result list | Required | Timecode, score, player, event type, every row aligned — determines both the editing order and the subtitles |
| Camera priority table | Required for multiple cameras | Goals use the main camera; reactions cut to the audience and the bench |
| Commentary audio | Use if available | Layered separately from the on-site sound |
| Score bar and data bar templates | Required | Font size, position and safe area fixed |
| Cover first frame | Required | Use the result shot |

**Do not generate match pictures, team crests, jerseys or players' faces**; slow motion uses the material's own speed change, and does not use generated frame interpolation to create moments. Generation only fills in transitions, empty shots and data bar backgrounds.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and voice-over](../../methods/scriptsAndNarration.md) 1, 3 | Do not write a script; write a result list + play order; mark "what changed" for each play |
| S2–S3 | — | Do not make character sheets; make only the score bar, data bar and cover first frame |
| S4 | [Shot design](../../methods/shotDesign.md) 4; [Prompt writing](../../methods/promptWriting.md) 2 | Write only pickup shots (transitions, empty shots, data bar backgrounds), one delivery goal per sentence |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Cut the plays first, then fill in pickup shots; insert pickups between plays, not inside actions |
| S6 | [Sound](../../methods/sound.md) 2, 6 | On-site sound as the bed, commentary raising the peaks, music giving way; check the score and player names word for word |

This category does not use: story and drama, asset design, performance and movement, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the one-sentence result and the duration version first | Specifications |
| S1 | Result list + play order | Result list |
| S2 | Multi-camera material, commentary audio, score data | Material table |
| S3 | Score bar, data bar, cover first frame | Graphic assets |
| S4 | Pickup shot prompts (may be empty) | Pickup shot list |
| S5 | Cut plays → fill in pickup shots | Rough cut |
| S6 | On-site sound, commentary, music, subtitles | Mixdown version |
| S7 | Accept per the section 8 checklist | Short version + long version |

## 8. Acceptance checklist

- [ ] Duration and play count match section 3
- [ ] The score or the most explosive ball is given in the first 3 seconds (within the first 15 seconds for the long version)
- [ ] Every play makes clear "what changed"
- [ ] The decider gets at least 8 seconds
- [ ] Score, time, player names and numbers checked word for word
- [ ] No generated match pictures, team crests, jerseys or players' faces
- [ ] Full-picture impact (flash white, screen shake) ≤ 3
- [ ] The vertical and horizontal versions each stand on their own, not cropped

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Only goals piled up; you cannot tell who won | The result is not up front | Add a result bar at the start; re-arrange plays by causality |
| Neutral viewers do not understand the background | Assumed the audience watched the match | Add one caption card in the reverse setup segment |
| The main subject runs out of frame in the vertical version | Hard-cropped the center | Pan from horizontal to vertical following the subject |
| Music covers the commentary | Music fills everything | Push the music down during commentary segments |
| The score bar does not match the actual score | Did not check against the result list while editing | Take each play's score bar from the result list, not from memory |
| Neutral viewers do not know who is who | Players are only numbers | Show a name bar the first time a key player appears |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "The final of our city's amateur football league; I filmed with two cameras and want to post highlights."
- Settled values: two-camera live material; vertical 60 seconds.
- One-sentence result: "The blue team came back from 1–2 down in the 88th minute to win the title."

Result list (an S1 output):

| Timecode | Score | Player | Event | What changed |
|---|---|---|---|---|
| 23' | 1:0 | Red 9 | Goal | Red team leads |
| 61' | 1:1 | Blue 7 | Goal | Equalizer; the blue team starts pushing up |
| 79' | 1:1 | Blue goalkeeper | Penalty save | Preserves the tie |
| 88' | 1:2 | Blue 10 | Goal | Comeback |

Structure in practice: 0–3 seconds the kick in the 88th minute + score bar "1:2"; 3–9 seconds a caption card "Trailing at halftime, the blue team lost the final last year"; 9–45 seconds the first three plays arranged by causality; 45–54 seconds the complete 88th-minute play, not cut up; 54–60 seconds the trophy lift + "see you next season".

The most easily made mistake: opening with the pre-match group photo. The result bar must come first, so that even muted you can tell who won.
