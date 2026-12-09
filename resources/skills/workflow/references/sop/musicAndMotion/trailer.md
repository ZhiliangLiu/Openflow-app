# Trailer

Two tests: **after watching, the viewer can restate "what is going to happen", but cannot say "what the result is".** If you show the result, it is a spoiler; if they cannot say what is going to happen, it is a mood piece. This category has only one job: control information—what to give, what to hide, what to mislead—decide it all first, then edit.

## 1. Applicable / not applicable

- Applicable: launch trailers for features, series, short dramas, events, courses, and games; teasers, official trailers, and short social versions. Long version 90–150 seconds, short version 15–60 seconds.
- Not applicable: the feature itself → `shortDrama/`, `promotionalVideos/`; behind-the-scenes → `documentariesAndEvents/processDocumentary.md`; pure material beat sync → `beatSyncedMontage.md`; event previews → `sportsAndEvents/eventPreview.md`; game promos → `gamingAndAnime/gamePromo.md`.
- **Three acts are the skeleton for every version**, and short versions compress along the same three acts: the cold open gives atmosphere, not events; escalation makes the question increasingly specific; after a silence, land the title and date.

## 2. Must-ask before starting

One at a time. Question 2 matters more than question 1—a trailer sells a question, not an answer.

1. Which three things must the audience know after watching?—write them as three sentences.
2. **Which one thing must absolutely not be given away**: the ending, the culprit, the twist, or who that person is?
3. Is there enough feature footage to edit to 90 seconds?—if the feature is generated in this project, choose from adopted segments.
4. Are the title and launch date set?

If they cannot answer, settle on conservative values: 120-second long version + 30-second short version, only three things given, ending and twist never given, and explain that it can be overridden.

## 3. Specifications

| Item | Long version (official trailer) | Short version (teaser / short video) |
|---|---|---|
| Duration | 90–150 seconds | 15–60 seconds |
| Narration | 3–6 short declarative sentences, falling between shots | 0–2 sentences; avoid if possible |
| Title card | Appears once, with a beat of silence before it | Appears once |
| Text card | 3–4 words, on screen < 1 second | 3–4 words, on screen < 0.5 seconds |

## 4. Structure

120-second long-version baseline:

| Section | Act | Duration | Proportion | What this section must accomplish |
|---|---|---|---|---|
| Cold open | One | 0–36 s | 0–30% | Wide shots, slow cuts; establish the world and protagonist; give atmosphere, not events |
| Escalation | Two | 36–90 s | 30–75% | Conflict is clear and cutting accelerates; layer information and make the question increasingly specific |
| Silence | Three | 90–102 s | 75–85% | Hold one beat: music drops, image holds |
| Title card | Three | 102–108 s | 85–90% | Land the title on the loudest hit; the text must hold |
| Ending | Three | 108–120 s | 90–100% | One line of date or one closing shot, then black |

30-second short version: cold open 0–6, escalation 6–18, silence 18–21, title card 21–24, ending 24–30 seconds. 60-second version: seconds × 2; 15-second version: remove the silence and arrange as 0–3 / 3–9 / 9–11 / 11–15 seconds.

Three hard constraints: write each act's intent in one sentence at the top of the storyboard table; rhythm follows the music—choose the music first and pin the three act turns to the music's build and burst; the beat of silence must be kept.

## 5. Asset list

| Asset | Needed? | Acceptance standard |
|---|---|---|
| Feature footage | Required | Split into two piles: "may be shown" and "must never be shown", physically separated into two folders |
| Title logotype | Required | Vector, with safe area; made in post, not drawn by the model |
| Launch information | Required | Date and title follow the final copy |
| Narration | Use if available | 3–6 sentences, written in advance |
| Music | Required | Choose first; mark the timings of the build, burst, and silence sections |
| Character assets | Only for pick-up shots | Reuse the feature's character boards; do not make new ones |

Most shots come from the feature; generation only fills "the one shot the feature does not have", reusing the feature's art style text and assets.

## 6. Methodology calls

The following files are all under `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and screenwriting](../../methods/storyDevelopment.md) 7 (suspense) | Write the information red-line table first (give / hide / mislead), then write one sentence of intent for each of the three acts; a trailer sells one specific question |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 6 | Reuse the feature's adopted assets; do not redo them; the protagonist looking like a different person in act two is the most fatal failure |
| S4 | [Shot design](../../methods/shotDesign.md) 2, 7; [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 7; [Sound](../../methods/sound.md) 5 | Write only pick-up shots; choose "the widest" from the feature for act one and "the most kinetic" for act two; cut a line of dialogue off as a cut point |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Choose the music first, then edit to the music |
| S6 | [Sound](../../methods/sound.md) 6, 9 | Land the title card on the loudest hit; separate narration and score |

Not used in this category: the evidence chain of script and narration.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Information red-line table + three-act intent | Specifications + red-line table |
| S1 | Choose music first, then arrange shots; mark which beat each cut lands on | Music structure table + shot table |
| S2 | Physically separate feature footage into two piles | Material table |
| S3 | Title logotype and music structure table in place | Graphics and music |
| S4 | Pick-up shot prompts (may be empty) | Pick-up shot list |
| S5 | Cut the three acts to the music | Rough cut |
| S6 | Narration, sound effects, title card | Mixed version |
| S7 | Long version + vertical version + short version; verify title and date word for word | Three final films |

## 8. Acceptance checklist

- [ ] Long version 90–150 seconds, short version 15–60 seconds
- [ ] All three acts are present, each with one sentence of intent
- [ ] Ending, true culprit, and twist are all withheld
- [ ] Narration is no more than 6 sentences, and none explains the image
- [ ] The title card lands on the loudest moment, after a beat of silence, and stays ≥ 1 second
- [ ] The main character is the same person across shots
- [ ] The vertical version is re-edited, not cropped
- [ ] Title and date are proofread word for word

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The ending is cut into the trailer | Footage not isolated | Create a "must not show" folder and keep it out of sight while editing |
| The cut does not fit the music | Picture edited before music | Choose the music first and pin the three acts to the build and burst |
| It keeps getting longer | Too many repeated shots | Cut repeated shots from act one and the escalation |
| Only atmosphere; cannot say what will happen | The escalation has no concrete conflict | Give the escalation three conflicts pointing to one person or one decision |
| Dialogue in the trailer is not in the feature | New lines written for the trailer | Use only dialogue that exists in the feature; pick-up shots do not get new lines |
| The vertical title card is cropped | Horizontal title simply scaled down | Lay out the title card separately for vertical |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to the actual case.

- Request: "The first season of our AI comic drama is finished, and we need a launch trailer."
- Settled values: the feature is the segments already adopted in this project; 120-second long version + 30-second short version; launch date set.
- Information red-line table (S0 output):

| Give | Hide | Mislead |
|---|---|---|
| She can hear the last words of objects | The cost is losing memories (show only one shot where she cannot name a familiar person) | Make people think the pawnshop owner is the villain |
| The pawnshop is about to be mortgaged to the money house | The money house's young master also has an identical bronze lock | — |

Three-act intent: act one "let people see this pawnshop and her hands"; act two "every time she uses the ability, she loses something"; act three "will she still use it?"

| Time | Section | What goes here |
|---|---|---|
| 0–36 s | Cold open | Wide view of the pawnshop, her touching the bronze lock, the line "don't open the door" |
| 36–90 s | Escalation | Exposing a fake, the deed, her mistaking someone, with cutting getting faster |
| 90–102 s | Silence | Music drops; she looks at her own hands |
| 102–108 s | Title card | The loudest hit lands the title |
| 108–120 s | Ending | Launch date + platform, then black |

The most common mistake: cutting the shot of the young master taking out the bronze lock into the escalation—that is the first season's twist and belongs to "must never be shown".
