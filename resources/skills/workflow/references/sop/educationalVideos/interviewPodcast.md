# Interview podcast

Deliver **a chain of judgements cut out of a conversation**: why he thinks this way, what forced it out of him, and under what conditions he would overturn it himself. The test: someone who never heard the original, watching only this clip, can they state one of the guest's judgements and its premise? If all they remember is one tough line, the clip has failed. The subject is the relationship between two people; the information is hidden in the follow-up questions, not in narration.

## 1. When it applies / when it does not

- Applies: two-person or multi-person long conversations, guest interviews, round tables; opinion clips re-cut from a livestream or recording.
- Does not apply: one-person teaching → `scienceExplainer.md` / `courseVideo.md` / `lectureClips.md`; a character piece using the interviewee as material → `documentariesAndEvents/personalDocumentary.md`; live-stream selling → `ecommerceAds/`; fictional conversation → `shortDrama/`.
- **Precondition**: the main work is editing, and generation only fills insert shots and graphics — if the user wants pure editing with no generation at all, state the boundary per section 1 of `sopRouting.md`.

## 2. Must-ask questions before starting

One at a time, each with two concrete options.

1. **Who is it for?** "Do they want to hear how this person thinks, or hear about one specific thing?" — The first cuts opinions, the second cuts events.
2. **How many tracks of material?** "Recorded on separate tracks, or only one mixed track?" — A mixed track can only be used in whole stretches; jump cuts will crack the audio.
3. **One long piece, or a series of short ones?** "A 20–60 minute full version, or 30–60 second opinion clips?"

If the answer is "you decide", settle on: two people on separate tracks, 45-second clips, original words kept, and state that these can be overruled.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Full version duration | 20–60 min | If it does not fit one episode, split into two by "question" |
| Clip duration | 30–60 s | 30 s for hook type; 45–60 s for substance type |
| Clip output | 1 clip per 6–8 minutes of source | 7–10 clips from 60 minutes of source; fewer than 7 means going back to S2 to re-cut, not padding |
| Subtitles | Burned-in throughout; keywords highlighted in clips | Readable when muted |
| Cameras | Main medium shot + reverse shot + close-up of hands on the table | With only one camera, use digital zoom of no more than 1.15× for a fake reverse shot |
| Editing discipline | Do not cut the limiting conditions and keep only the conclusion; do not present assumptions as facts; a clip's first sentence must hold in the original | |

## 4. Structure

The full version is chaptered by "question", not by time; each chapter title is a searchable question:

| Section | Share | What this section must accomplish |
|---|---|---|
| Cold open | 0–3% | The most informative original line, or a counter-question |
| Who he is | 3–6% | Only the one piece of identity needed to understand what follows |
| First question | 6–25% | Put him back into a concrete situation: what he could and could not choose then |
| Follow-up | 25–55% | Press one layer deeper on a cost or a counterexample — this is the line between an interview and a chat |
| Reversal | 55–75% | He overturns himself once, or admits something unfavourable |
| Back to now | 75–92% | Which of his current practices this experience changed |
| Close | 92–100% | One line in his own words, with no host summary |

60-second clip:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| Hook | 0–3 s | 0–5% | A conclusion or counter-intuitive original line, speaking straight away |
| Identity | 3–9 s | 5–15% | Who, and in what position, is saying it; one subtitle line solves it |
| Follow-up | 9–51 s | 15–85% | One follow-up + the reason and cost he gives; without a follow-up, go back to the source and re-cut |
| Landing | 51–60 s | 85–100% | One repeatable line, or "full version on the profile page" |

Three hard constraints: someone must be speaking in the first second of the clip; subtitles may supply identity only, never causality; content deleted from the full version cannot come back to life in a clip (both versions share one "already cut" list).

## 5. Asset list

| Asset | Needed | Board | Note |
|---|---|---|---|
| Location main view | Required | Yes (only when insert shots are to be generated) | Who sits where, where the light comes from, what is in the background; reused across sessions |
| Person on camera | Required | **no boards** | Real people go through live action only, never generated |
| Identity bar / quote card | Required | Graphic specification | Same layout throughout |
| Keyword card | Needed for clips | Graphic specification | No more than 6 characters per screen |
| Insert shots and table inserts | For transitions | No | Prefer what was shot that day |
| Transcript | Required | — | Sentence-by-sentence timecodes; select segments from the transcript |

**Do not create evidential images**: chat logs, ID documents, medical records and court judgments use real material or are omitted; generating a screenshot that "looks real" is the most serious failure in this category.

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 4, 5, 8 | No script; write a "question list + chapter table": one question per chapter, ordered by the follow-up chain |
| S2–S3 | — | Only the location main view (when insert shots are needed) and subtitle-card templates; no boards for people |
| S4 | [Light and colour](../../methods/lightingAndColor.md) 7; [Prompt writing](../../methods/promptWriting.md) 2 | Write prompts only for insert shots and table inserts; same light set and colour temperature as the location; mark each as "pickup" or "insert" and never pass it off as on-site footage |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | The main work is editing: align multi-camera, jump cuts, remove verbal tics and long pauses |
| S6 | [Sound](../../methods/sound.md) 9; [Script and narration](../../methods/scriptsAndNarration.md) 6 | Keep the original voice, do not replace it with dubbing; uniform loudness; highlight keywords, without decorative captions filling the screen |

Not used for this category: story and screenwriting, the character part of asset design, performance and movement.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the delivery form (full version + several clips) | Specifications |
| S1 | Question list + chapter table + clip candidates | Chapter table + candidate segments (with timecodes) |
| S2 | Inventory people, location and old material; cut candidate segments from the transcript | Asset table |
| S3 | Location main view, subtitle-card templates | Templates |
| S4 | Insert shot and graphic animation prompts (may be empty) | Pickup list |
| S5 | Edit the full version → clips | Full version + clips |
| S6 | Subtitles, loudness, keywords | Mix + subtitles |
| S7 | Accept the full version and clips separately; attach the already-cut list | Finished video + attachments |

## 8. Acceptance checklist

- [ ] Full version 20–60 minutes; every chapter title is a question
- [ ] The cold open's first sentence holds in the original
- [ ] Clips 30–60 seconds; 7–10 clips from 60 minutes of source
- [ ] Someone is speaking in the first second of every clip, and within 6 seconds you know what it is about
- [ ] Every follow-up is followed by one layer of cost or one counterexample
- [ ] No narration summarises the guest for them
- [ ] Subtitles checked word for word against the transcript

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The full version reads like a transcript | Cut by time | One question per chapter; cut greetings and repetition |
| You open a clip and cannot tell what it is about | It starts mid-sentence | Give the conclusion in the first 3 seconds and add one identity subtitle line at 3–9 seconds |
| The meaning is cut crooked | The hook line does not hold outside its context | Change the hook, or add the premise immediately after it |
| The vertical crop leaves half a face | Straight centre crop | Split screen top and bottom, or follow the focus, re-framing by the person's position |
| Mixed-track material cracks at jump cuts | Only one audio track | Do not jump cut; hide the break with insert shots and subtitle cards |
| The host talks more than the guest | Follow-up questions turned into speeches | Keep only one question and cut the rest |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is.

- Request: "We recorded a 60-minute conversation with a village doctor who has practised for 20 years."
- Settled values: two people on separate tracks; a 45-minute full version + 8 clips; original words kept.
- One sentence: after watching, you can say "he refused to move to the city three times, and the cost was seeing his daughter only four times a year".

Chapter table (one question per chapter):

| Chapter | Question title | Source timecode |
|---|---|---|
| 1 | How far does a village doctor walk in a day? | 00:03:20–00:11:40 |
| 2 | Why did he refuse the city hospital three times? | 00:11:40–00:24:10 |
| 3 | When did he think about giving up? | 00:24:10–00:36:00 |
| 4 | What is the first thing he does every day now? | 00:36:00–00:44:30 |

60-second clip (from chapter 2): 0–3 s "I turned down the city three times."; 3–9 s subtitle "village doctor, 20 years in practice"; 9–51 s the host follows up, "why did you refuse the third time too", and he states the cost: "that year I was the only doctor left in the village, my daughter was at school in the city, and I saw her four times a year"; 51–60 s landing "full version on the profile page".

The most common mistake: cutting the hook to just "I turned down the city three times" without the premise that follows, so it sounds like boasting. Add "that year I was the only doctor left in the village" right after the hook.
