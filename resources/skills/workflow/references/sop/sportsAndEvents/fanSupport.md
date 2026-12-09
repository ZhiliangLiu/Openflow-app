# Fan support

Criterion: **one slogan, a few fan moments, one collective burst, and the emotion holds after watching.** You can make fan support without match footage: original illustrations, hand-drawn stands, fan selfies, spoken memories, original slogans and chants, data visualization.

## 1. Applicable / not applicable

- Applicable: pre-match support, post-match thanks, player birthdays and farewells, stand culture, fan group recruitment, away-trip records; short version 30 seconds, long version 90–180 seconds.
- Not applicable: event result recaps → `eventHighlights.md`; pre-match information previews → `eventPreview.md`.
- **One-sentence criterion: are the protagonists the people in the stands and that slogan?** If yes, follow this document; if match rounds dominate, go to `eventHighlights.md`.

## 2. Must-ask before starting

One at a time.

1. Who is being supported: the team, a certain player, or the fan group itself? — Determines the main visual and the form of address.
2. What material is on hand: stand selfies, away-trip records, or does it all rely on generated illustrations or atmosphere? — Determines the ratio of live action to generation.
3. Is the emotional landing point passion, warmth, or farewell? — Determines the music tempo and rhythm.
4. A 30-second short version, or a 90–180 second long version? — Determines the number of memory points.

If they cannot answer, settle conservative values: 30-second short version, landing point "passion", and state that this can be overturned.

## 3. Specifications

| Item | Short version | Long version |
|---|---|---|
| Duration | 30 seconds | 90 / 120 / 180 seconds (120 seconds baseline) |
| Slogan | 1 line for the whole film | 1 line for the whole film |
| Subtitles | Avoid the bottom and right edge of the picture; do not cover the slogan | Same as the short version |

## 4. Structure

| Segment | Short version | Long version 120 seconds | Proportion | What this segment must accomplish |
|---|---|---|---|---|
| Emotion first | 0–3 seconds | 0–12 seconds | 0–10% | One shot sets the tone: stands, rain, scarf, empty ground; no title sequence |
| Who we are | 3–9 seconds | 12–36 seconds | 10–30% | Which city, which team, which group of people; one slogan or one place name |
| Memory points | 9–21 seconds | 36–84 seconds | 30–70% | 3 moments in the short version, 5 in the long version: the hug after a goal, away trips, an old fan, a child |
| Collective shot | 21–27 seconds | 84–108 seconds | 70–90% | Chanting, drums and flags rise together; the emotional peak of the film |
| One-line landing | 27–30 seconds | 108–120 seconds | 90–100% | The slogan, a date, or "see you at the next match"; hold, no fade-out |

The 90-second and 180-second versions use the same proportions.

Three hard constraints: one film chants only one slogan; the peak goes to the collective shot, with one beat of quiet before and after; do not attack the opponent, do not start fights.

## 5. Asset list

| Asset | Needed | Qualification standard |
|---|---|---|
| Stand and away-trip material | Required | Categorized by stands, streets, away trips and families |
| Slogan and lettering | Required | Uniform font and size; applied in post, not left for the model to draw |
| Fan group logo | Required if present | Vector graphics, composited in post |
| Music and cheer songs | Required | Clear beat and chant segments |

Generation only fills in atmosphere shots (empty ground, lights, flags, stands in an original illustration style); do not generate real players' faces, and do not insert them between live-action close-ups.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and voice-over](../../methods/scriptsAndNarration.md) 1, 5 | Do not write a script; write one slogan + 3–5 memory points, each marked with its material source |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 | Do not create character sheets; make only the slogan caption card, date end card and subtitle template |
| S4 | [Shot design](../../methods/shotDesign.md) 7; [Light and color](../../methods/lightingAndColor.md) 7; [Prompt writing](../../methods/promptWriting.md) 2 | Write only atmosphere pickup shots, one delivery goal per sentence; same grading as the live-action material |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Arrange the memory points first, then see which kind of atmosphere shot is missing |
| S6 | [Sound](../../methods/sound.md) 2, 6 | On-site sound takes priority; music gives way; do not cover the chant segment with subtitles |

This category does not use: story and drama, performance and movement, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the duration, emotional landing point and one slogan | Specification table |
| S1 | One slogan + memory points | Script |
| S2 | Inventory stands, away trips, music and logos | Material table |
| S3 | Slogan caption card, date end card, subtitle template | Templates |
| S4 | Atmosphere pickup shot prompts (may be empty) | Pickup shot list |
| S5 | Arrange memory points → pickup shots | Rough cut |
| S6 | On-site sound, music, slogan subtitles | Mixdown version |
| S7 | Accept per section 8 | Finished film |

## 8. Acceptance checklist

- [ ] No generated real players' faces
- [ ] Slogan and date proofread word for word; only one slogan in the whole film
- [ ] The peak goes to the collective shot, with one beat of quiet before and after
- [ ] Duration and the five-segment proportions follow the table

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The player's face "looks almost right but not right" | Used generation to replace a real person | Delete it; use the back, a silhouette or a distant shot instead |
| Emotion is pinned the whole time; no feeling after watching | No landing point, no breathing | Give the peak to the collective shot, leave quiet before and after |
| The chant is covered by the score | The score is pushed too full | Push the score down during the chant, keeping the on-site audio as the main track |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "Our fan club wants to make a support video for the last home match."
- Settled values: short version 30 seconds; landing point "passion"; material is stand and away-trip photos taken by members.

Memory point list (an S1 output):
- Memory point 1: chanting on the away-trip bus
- Memory point 2: an old white-haired fan in the stands
- Memory point 3: the back of a child entering the stadium for the first time

Structure in practice: 0–3 seconds a single scarf held up in the rain; 3–9 seconds "North Stand, ten years"; 9–21 seconds the three moments cut in one after another; 21–27 seconds the whole stadium raises scarves at the same time; 27–30 seconds the slogan "we have always been here", hold.

The most easily made mistake: music pinned at full from beginning to end. Leave half a second of quiet before the collective chant rises at 21 seconds; that is when the impact comes out.
