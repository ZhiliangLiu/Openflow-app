# Livestream clips

Cut short videos that can be published independently from a **livestream replay**: one clip cuts only one complete paragraph (problem → reaction → solution), to gain organic traffic, drive search, and funnel viewers to the livestream room or the product page. The mainline is editing; generation only fills in empty shots.

## 1. Applicable / not applicable

- Applicable: you have a sales livestream replay on hand and need to cut short videos that can be watched on their own.
- Not applicable: going on camera to re-tell according to a script → `salesPitch.md`; product detail display → `productVideo.md`; ad-delivery material → `feedAds.md`; lecture-style livestream replays → `educationalVideos/lectureClips.md`.
- **One-sentence criterion: after cutting, does this clip still hold without the host's name?** If yes, viewers will save it and go search; if not, it is just a cut piece of "high energy".
- Boundary of this skill: if the user only wants pure editing and does not need any generated picture or packaging at all, state the boundary per section 1 of `sopRouting.md`, and only do the editing plan and subtitles.

## 2. Must-ask before starting

In order, one at a time.

1. Who watches this clip: people who are already choosing this kind of thing, or people who happen to scroll past? — Determines whether the opening cuts at the "problem sentence" or the "conclusion sentence".
2. Which segment of the original is a complete "problem → reaction → solution"? — Give a timecode, not "around the half-hour mark".
3. After watching, what word do you want them to search? — The title and comment-section keywords point to this word, not the host's name.
4. Is a shopping cart attached, and which one? — The cart content must match what the clip says.

If they cannot answer, settle conservative values: 45 seconds, cut only one paragraph, no narration, and state that this can be overturned.

## 3. Specifications

| Type | Opening | Middle | Ending | Typical duration |
|---|---|---|---|---|
| Problem type | Problem sentence | Judgment and correction | Actionable conclusion | 35–60 seconds |
| Comparison type | Two options side by side | One usage result for each | One sentence "which to choose" | 40–60 seconds |
| Pitfall-avoidance type | Common wrong practice | Why it is wrong, the cost | Correct practice | 20–45 seconds |

| Item | Starting value | Note |
|---|---|---|
| Duration | 15–60 seconds | The information must close the loop; over 60 seconds requires a complete case |
| Vertical | The original is mostly horizontal; cutting vertical requires re-composition | Face and product both in frame |
| Opening | Cut in from the middle of the problem sentence, get to the point in 0–1.5 seconds | Do not keep "familiars" ("hello everyone") or "welcome to the livestream room" |
| Subtitles | Hard subtitles throughout, aligned word for word with the original audio | You may remove filler words, but not change the meaning |

A 45-second clip usually requires removing over 95% from a 20–40 minute original. There is only one criterion: does this passage still hold outside the livestream context?

## 4. Structure

Problem type, 45-second baseline; comparison type and pitfall-avoidance type change the segment names but keep the proportions:

| Segment | Duration | Proportion | What this segment must accomplish |
|---|---|---|---|
| Problem sentence straight in | 0–1.5 seconds | 0–3.3% | The sharpest half of the original sentence; no opening remarks, no cover card |
| Pain point made concrete | 1.5–8 seconds | 3.3–17.8% | The host names a specific scenario and cost, not generalities |
| Real judgment / correction | 8–25 seconds | 17.8–55.6% | This segment is the value: why they judge it this way, what common saying they correct |
| Reusable conclusion | 25–40 seconds | 55.6–88.9% | One sentence to take away or one actionable step ("look at this line on the care label") |
| Ending + search handoff | 40–45 seconds | 88.9–100% | One closing sentence; the title and keywords point to the word the user will search |

Five hard constraints: keep only one closed loop per clip; do not change the original meaning; keep the real tone and pauses; do not add fabricated subtitles, do not change numbers, prices or specs; the ending delivers "something takeable", not a high-energy twist.

## 5. Asset list

| Type | Quantity | Must make a sheet | Description |
|---|---|---|---|
| Livestream replay original | 1 session or several segments | No | Keep the original file and timecodes |
| Host's image | Reuse | No | Do not generate, do not swap the face, do not swap the voice |
| Physical product | As needed | No | Consistent with the link; physical details shot live |
| Corroborating material | As needed | No | Test reports, ingredient lists, care labels, price tags: shot live, do not generate readings |
| Caption cards / styled text | 1 set | No | Overlaid in post; use only words from the original lines |

**This category basically does no generation**: use it only when an empty shot, a schematic background or a transition needs to be added; generated content must not replace the host's face, the physical product or any reading.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and voice-over](../../methods/scriptsAndNarration.md) 1, 3, 4, 6, 8 | Do not write a script; this is **segment selection**: mark 5–8 candidate closed loops per "problem—reaction—solution", choose 1; the clip's "lines" are the original words, only deleted, not changed |
| S2–S3 | — | Do not make asset sheets; make only a caption card template and a cover first frame |
| S4 | [Light and color](../../methods/lightingAndColor.md) 7; [Prompt writing](../../methods/promptWriting.md) 2 | Write only 1–2 prompts when filling in empty shots; lock the same light direction and color temperature as the original, otherwise it is obvious it was pasted on |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | The mainline is editing: cut points, re-composition, removing filler words, adding subtitles |
| S6 | [Sound](../../methods/sound.md) 6, 9; [Script and voice-over](../../methods/scriptsAndNarration.md) 6 | Original audio first; build the timeline to the original audio first, then delete redundancy according to the subtitles; keep one pause or slip of the tongue; push the background music down so it does not cover the voices |

This category does not use: story and drama, asset design, performance and movement, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the clip type and duration | One-page specification |
| S1 | Segment selection: 5–8 candidate closed loops, choose 1 | Candidate segment list (with timecodes) |
| S2 | Inventory the original, the product link and the corroborating material | Material table |
| S3 | Do not make asset images; make only a caption card template and a cover | Caption card template + cover |
| S4 | Write 1–2 prompts when an empty shot is needed, otherwise skip | Pickup shot list (may be empty) |
| S5 | Edit, re-compose vertical, overlay pickup shots | Edited master |
| S6 | Word-for-word subtitle alignment, mixing | Subtitles + mixdown |
| S7 | Accept per section 8; put the clip back into the original segment to check the meaning | Finished film |

## 8. Acceptance checklist

- [ ] The type is stated, the segment names match the type, and the duration is 15–60 seconds
- [ ] 0–1.5 seconds go straight into the problem sentence
- [ ] One clip has only one complete closed loop
- [ ] Subtitles are aligned word for word with the original audio; meaning, numbers, prices and specs unchanged; putting it back into the original segment does not change the meaning
- [ ] The physical product, test reports and price tags are all shot live, with no generated readings
- [ ] The cart content matches the clip
- [ ] The title and keywords point to the word the user will search
- [ ] Generation is used only for empty shots, schematics and transitions, and does not replace the host's face

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The first 1.5 seconds are "familiars" | Edited like a livestream opening | Cut in from the middle of the problem sentence; delete the cover card and follow prompts entirely |
| Has views but no saves, looks like an ad | Only cut the "loudest 30 seconds", or cut it too smooth and rewrote the subtitles | Add the complete closed loop; keep one pause; subtitles back to the original words |
| The meaning was cut crooked | Cut away the qualifying conditions before and after | Add one qualifying sentence and check it against the original segment |
| One-off traffic | No search handoff | Change the title and keywords to words the user will search |
| The product in the clip is not the one in the cart link | Changed color or spec | One clip for one spec; when the link changes, re-cut |
| Removing filler words also removed qualifying conditions | Looked only at character count | After deleting words, put the clip back into the original segment and listen to it; it only passes if the meaning is unchanged |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "I sell wool sweaters in my own livestream room; I have a 2-hour replay and want to cut a few clips."
- Settled values: for people who are choosing wool sweaters; problem type, 45 seconds; after watching, want them to search "how to wash a wool sweater"; attach the one sold in this session.
- One sentence: remove the host's name, and this clip is still a useful "why does wool shrink".

Candidate segment list (an S1 output):

| Candidate | Original timecode | Closed loop | Type | Select |
|---|---|---|---|---|
| 1 | 00:42:10–00:43:05 | Why it shrinks after washing → it is the water temperature and the spin-dry → "look at the icon of a hand and a basin on the care label" | Problem type | Yes |
| 2 | 01:05:30–01:06:40 | How to choose between 60-count and 80-count → one wearing result for each → "choose 60-count for commuting" | Comparison type | Backup; cut separately |
| 3 | 01:30:00–01:30:20 | "Familiars, three, two, one, link is up" | No closed loop | No |

Candidate 1 is cut as: 0–1.5 seconds cut in from the middle of "why does yours shrink right after washing"; 8–25 seconds keep the moment she picks up the care label and points it at the camera and one slip of the tongue; 40–45 seconds land on "look at this icon"; the title reads "how to wash a wool sweater without shrinking it".

The most easily made mistake: cutting away her later sentence "I mean this one", which turns the clip into out-of-context quoting.
