# Lecture clips

Re-cut **a class that has already been taught** into things that can be watched independently: a livestream, a screen recording, a replay. Do not reteach; only decide where the knife falls. Criterion: hand any cut segment to someone who has not attended, and within 6 seconds do they know what they are watching? If not, the boundary was cut wrong, not the editing insufficiently flashy.

## 1. Applicable / not applicable

- Applicable: secondary editing of livestream replays, screen-recorded classes, internal training recordings, talks and open classes; the same material must produce both a "complete chapter version" and several clips.
- Not applicable: a class that has not happened yet → `courseVideo.md` / `skillTutorial.md`; live sales with co-hosts → `ecommerceAds/livestreamClips.md`; interviews and roundtables → `interviewPodcast.md`.
- The mainline is editing, and generation only fills in diagrams and demonstration animations; when the user only wants pure editing and does not need any generation, state the boundary per section 1 of `sopRouting.md`.

## 2. Must-ask before starting

One at a time, each with two concrete options.

1. **What must be delivered this time?** "One chaptered replay, 6–10 clips, or both?"
2. **Is there a slide deck?** — With a slide deck, the knife follows the page turns; without it, the knife can only follow the speech paragraphs.
3. **What do the clips favor: quotable viewpoints, Q&A, or cases and operation demos?**

If they say "you decide", settle: one chaptered replay + 6 clips, cut at slide deck boundaries, and state that this can be overturned.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Replay sections | 8–15 minutes each, 1–2 chapters each | Each section has 2–4 knowledge points |
| Chapters | Split 60 minutes into 6–10 chapters | One boundary every 6–10 minutes, with the boundary at a page turn |
| Clip types | Quotable viewpoint 30–90 seconds; Q&A 2–5 minutes; case 5–10 minutes; operation demo 3–8 minutes | Each clip must fall into one type |
| Subtitles | Horizontal: ≤ 20 characters per line, one line per screen; vertical clips get their font size re-decided | No typos or variant characters |
| Cut-point discipline | Do not cut in the middle of a sentence; titles written as questions or conclusions, not "shocking" or "must watch" | |

## 4. Structure

Two deliverables, two structures; do not mix them.

**Complete replay** (by agenda, boundaries determined by the agenda): keep the opening to ≤ 30 seconds (the speaker says "what this class solves"; cut the pleasantries); at the start of each chapter, one chapter card (chapter number + one-sentence conclusion, 2 seconds); keep the lecture and board demonstrations within chapters, delete device debugging, drinking water and searching for files; at the end, a review checklist + homework or next step, end card 5 seconds.

**Clips** (60-second baseline):

| Segment | Duration | Proportion | What this segment must accomplish |
|---|---|---|---|
| Hook | 0–3 seconds | 0–5% | Lead with the conclusion, speak directly |
| Lead-in | 3–9 seconds | 5–15% | Reuse the same 6-second lead-in, stating "which chapter, what it covers" |
| Argument | 9–45 seconds | 15–75% | One reason + one demo or piece of data |
| Landing | 45–60 seconds | 75–100% | One actionable sentence, or "full version on the homepage" |

Other types stretch the argument segment by duration, while the hook and landing still take 5% and 25%.

Hard constraints: the knife follows the page turns, not the speech pauses (cut 2–3 seconds before the transition point); leave 2–3 seconds of buffer before and after each clip; give only one sentence of context at the start of each segment; write titles as questions or conclusions; one batch of clips uses the same lead-in and the same set of parameters.

## 5. Asset list

| Asset | Needed | Make a sheet | Description |
|---|---|---|---|
| Slide deck and transcript | Required | — | Record the page-turn time points separately as the basis for cut points; check cut points against the transcript |
| Chapter card / keyword card | Required | Graphic spec | One template, same layout for the whole batch; no more than 8 characters per screen |
| Opening and transitions | Required | Graphic spec | Uniform 3–5 seconds, not customized per clip |
| Diagrams / demonstration animations | Needed when there are difficult points | As appropriate | Make them only for abstract mechanisms; if a real demo can be filmed, skip the animation; generated pictures are marked "schematic" |

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and voice-over](../../methods/scriptsAndNarration.md) 1, 4, 6 | Produce two tables: a chapter table (by agenda) + a clip candidate table (pick a few each of conclusions, counter-intuitive points, numbers, stories and controversies) |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1; [Light and color](../../methods/lightingAndColor.md) 6 | Fix the diagram color scheme once, so it does not drift across shots |
| S4 | [Shot design](../../methods/shotDesign.md) 7; [Prompt writing](../../methods/promptWriting.md) 1 | Write only for pickup diagrams and demonstration animations; give schematic shots a fixed viewpoint and distance ("straight down, 40 cm from the desk"), written in three beats "appear → annotate → hold" |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Chapter first, then cut clips; export the whole batch at once with uniform parameters |
| S6 | [Sound](../../methods/sound.md) 9; [Script and voice-over](../../methods/scriptsAndNarration.md) 6 | Remove verbal tics and long pauses; uniform loudness for the whole batch |

This category does not use: story and drama, performance and movement, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the delivery form and clip count; obtain the original, slide deck and transcript | Specifications |
| S1 | Chapter table + clip candidate table | Two tables |
| S2 | Inventory the original, slide deck and transcript | Material table |
| S3 | Produce one unified set of chapter cards, keyword cards and opening | Templates |
| S4 | Diagram and demonstration animation prompts (may be empty) | Pickup shot list |
| S5 | Chapterize → cut clips | Replay + clips |
| S6 | Subtitles, loudness | Subtitles + mixdown |
| S7 | Accept the replay and clips separately; attach the chapter list and the deleted-content list | Finished films + attachments |

## 8. Acceptance checklist

- [ ] Watched alone, any segment tells you within 6 seconds what it is about
- [ ] No segment starts in the middle of a sentence; each clip has 2–3 seconds before and after
- [ ] Every clip falls into one of the four types and its duration falls in the corresponding range
- [ ] The complete replay can jump between chapters; 60 minutes is split into 6–10 chapters
- [ ] Subtitle line width is suitable, and terms and proper nouns have been checked

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Clicking a clip, you cannot tell what it is about | Cut at speech pauses, in the middle of a sentence | Cut at page turns instead, 2–3 seconds before the transition point |
| A batch of clips looks like eight different events | Each clip has its own opening | Fix one 6-second lead-in and reuse it for the whole batch |
| No information in the first 30 seconds | Pleasantries and debugging kept | Start from the sentence "what this class solves" |
| Chapter card titles are noun phrases | Copied the PPT titles | Change to questions or conclusions: "which item does the budget start from?" |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "A 60-minute livestream class 'How beginners make an annual budget', with PPT; want to cut a replay and clips."
- Settled values: 1 chaptered replay + 6 clips; cut at page turns.
- One sentence: any segment sent out alone tells you within 6 seconds "which step of the budget this is about".

Chapter table (cut at page-turn points):

| Chapter | Conclusion-style title | Original timecode | Page-turn point |
|---|---|---|---|
| Opening | This class helps you make your first annual budget | 00:02:10–00:02:40 | Page 2 |
| 1 | Start the budget from fixed expenses | 00:02:40–00:10:30 | Page 3 |
| 2 | Set aside 10% every month as "unexpected" | 00:10:30–00:18:50 | Page 8 |
| 3 | Break the annual big items down to each month | 00:18:50–00:27:20 | Page 12 |

Clip candidates:

| Clip | Type | Duration | Source |
|---|---|---|---|
| "Why calculate fixed expenses first" | Quotable viewpoint | 50 seconds | Chapter 1 from 00:04:12, cut 2 seconds before the page turn |
| Student asks "what if my salary is not fixed" | Q&A | 3 minutes | Chapter 2 from 00:15:30 |

The most easily made mistake: the knife lands on the speaker's pause, and the first second of the new clip is "um…". Cut 2–3 seconds before the page turn, and there is someone speaking in the first second.
