# Event preview

Criterion: **muted, looking only at the text on the picture, can you say "who plays whom, on what date and at what time, where to watch".** Missing any of the three makes it a useless film. A film trailer hides the ending; an event preview hides what has not happened yet and may still change — tendencies, starting lineups, injuries, results. So there is one extra step: what to give, what to hide, and how to label "this is a prediction".

## 1. Applicable / not applicable

- Applicable: single-match previews 1–7 days before the match, series and league round previews, ticket sales and registration, weekly event previews; short version 30 seconds, long version 60 seconds.
- Not applicable: post-match recaps → `eventHighlights.md`; fan-emotion-oriented → `fanSupport.md`; on-site opening films → `documentariesAndEvents/eventOpening.md`; film and series trailers → `musicAndMotion/trailer.md`.
- **Schedules change every day**: make the matchup card, schedule graphic and end card as replaceable layers, so a date change only swaps the text instead of redoing everything.

## 2. Must-ask before starting

One at a time. Question 3 determines the boundary — anything unconfirmed is simply not given; giving it and then being proven wrong hurts more than not giving it.

1. Are the time, place and way to watch fixed? Could the date change? — If the date may change, first make only a "to be determined" version.
2. What three things must viewers know after watching? — Write them as three sentences.
3. **Which information must not be given**: starting lineups, injuries, internal news, transfer rumors?
4. What past footage, team crests and player images do you have? — Determines what uses live action and what uses neutral graphics.

If they cannot answer, settle conservative values: 30-second short version, give only confirmed information, use self-made neutral graphics for team crests, and state that this can be overturned.

## 3. Specifications

| Item | Short version | Long version |
|---|---|---|
| Duration | 30 seconds | 60 seconds |
| First frame | The matchup or time appears at second 0; no station logo animation | Same as the short version |
| Clip length | 1.5–3 seconds | 2–5 seconds |
| End card hold | ≥ 2 seconds | ≥ 3 seconds |
| Wording boundary | Predictions carry qualifiers such as "prediction" or "current situation"; only ask questions, do not draw final conclusions | |

## 4. Structure

| Segment | Short version | Long version | Proportion | What this segment must accomplish |
|---|---|---|---|---|
| Lead-in | 0–3 seconds | 0–6 seconds | 0–10% | One action or one confrontation, with one question; no station logo |
| Matchup background | 3–9 seconds | 6–18 seconds | 10–30% | Who plays whom, what competition, what stage |
| Highlights to watch | 9–21 seconds | 18–42 seconds | 30–70% | 2 in the short version, 3 in the long version, each with 1–2 clips as evidence |
| Schedule and bracket | 21–27 seconds | 42–54 seconds | 70–90% | Time, place, how to watch, advancement path; this segment must be replaceable |
| One-question ending | 27–30 seconds | 54–60 seconds | 90–100% | Throw out a concrete question and do not answer it |

Three hard constraints: information in three layers — must know (time, matchup, entry), bonus (form, head-to-head, already-public injuries), do not want (data dumps, long quotes, unconfirmed rumors); only ask questions, do not conclude ("can this defense survive the playoffs" is fine, "they will definitely lose" is not); use fast cuts for scoring streaks, and give enough time to read the bracket and data comparisons.

## 5. Asset list

| Asset | Needed | Qualification standard |
|---|---|---|
| Matchup card and schedule graphic | Required | Layered and replaceable, with an "updated on" date in the corner; core asset |
| Team crests and team colors | Use if available | Vector graphics or self-made neutral graphics |
| Player images and historical footage | Use if available | Match the two sides playing |
| Data table | Required | Records, rankings, head-to-head history; mark the verification date for each item |
| Time, place and entry | Required | Proofread word for word |
| End card template | Required | Three lines: date, place, entry |

What must be made is the "information list", not a mood sheet. Generation only fills in atmosphere, transitions and data bar backgrounds; do not generate match pictures, players' faces or team crests.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and drama](../../methods/storyDevelopment.md) 7 (suspense); [Script and voice-over](../../methods/scriptsAndNarration.md) 2, 3 | One question + highlights, each highlight backed by 1–2 clips as evidence; the more concrete the question, the more viewers know what they are waiting for |
| S2–S3 | — | Inventory "things that will change": schedule, rankings, injuries, entry; mark the verification date for each; make the matchup card, schedule graphic and end card as replaceable layers |
| S4 | [Shot design](../../methods/shotDesign.md) 4; [Prompt writing](../../methods/promptWriting.md) 2 | Write only pickup shots, one delivery goal per sentence |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Build the skeleton first, then fill in clips; if clips are insufficient, reduce the highlights instead of stretching |
| S6 | [Sound](../../methods/sound.md) 3; [Script and voice-over](../../methods/scriptsAndNarration.md) 6 | Sound effects are used for segmentation, not changed at every cut; one caption card, one concept |

This category does not use: asset design, performance and movement, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Three-layer information table + duration version | Specifications |
| S1 | One question + highlights + clip evidence | Script |
| S2 | Mark the verification date and owner for each thing that will change | Information table |
| S3 | Matchup card, schedule graphic, end card (replaceable layers) | Graphic assets |
| S4 | Pickup shot prompts (may be empty) | Pickup shot list |
| S5 | Skeleton → fill in clips | Rough cut |
| S6 | Sound effects, music, caption cards | Mixdown version |
| S7 | Layout each aspect ratio; proofread time, place and entry word for word; date-change contingency plan | Finished film + replaceable project |

## 8. Acceptance checklist

- [ ] Duration per section 3
- [ ] Time, place, matchup and way to watch proofread word for word
- [ ] The opening is an action or confrontation, and the matchup or time already appears
- [ ] The three must-know things are clear, with no data dump
- [ ] Predictions carry qualifiers, with no conclusion-style judgments; rumors are not treated as facts
- [ ] The bracket has an updated date and is a replaceable layer
- [ ] Readable without sound; the end card holds long enough

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Wrote the result in | Wanted to create certainty | Change to a question |
| Wrong date or kickoff time | Copied an old screenshot | Verify through official channels |
| Turned into highlights | Used highlight footage as the main body | Delete shots that do not support the highlights |
| Information already outdated when published | It sat for a few days after finishing | Put an updated date on the end card; a date change only swaps layers |
| The 30-second version stuffed with three highlights | Reluctant to cut | Keep only 2 for 30 seconds |
| Team names on the matchup card use abbreviations | Saved space | Use the official full names; abbreviations only in the voice-over |
| Schedule changed after publishing and nobody handled it | No owner | Write an owner for every item in the information table; replace the layer on the day of the change |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "The semifinal of the city amateur basketball league is on Saturday night; make a preview."
- Settled values: short version 30 seconds; the picture uses self-shot footage from both teams' past matches; team crests are self-made color blocks with numbers.
- Three-layer information table (an S0 output):

| Layer | Content |
|---|---|
| Must know | December 13, 19:00, at a certain gymnasium, Team A vs Team B, free on site and simulcast online |
| Bonus | The two teams are 1–1 in the regular season; Team A's No. 3 averages 25 points per game |
| Do not want | Rumors about Team B's key player's injury (unconfirmed); any score predictions |

| Time | Segment | What goes in |
|---|---|---|
| 0–3 seconds | Lead-in | One confrontation from the teams' last meeting; subtitle "last time they went to overtime" |
| 3–9 seconds | Matchup background | Team A vs Team B, semifinal, the winner advances to the final |
| 9–21 seconds | Highlights to watch | Two: Team A's No. 3 driving; Team B's zone defense |
| 21–27 seconds | Schedule and bracket | Time, place, livestream entry (replaceable layers, updated date in the corner) |
| 27–30 seconds | One question | "Who can survive overtime this time?" |

The most easily made mistake: treating injury rumors as highlights. Do not say what is unconfirmed; leave the question to the match.
