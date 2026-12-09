# Music video

Pair a complete song with a set of images. Test: **with the picture off and only the song playing, it is still a complete song; with the sound off and only the picture, it is still a film.** If only one side holds up, it is an illustration or a soundtrack.

## 1. Applicable / not applicable

- Applicable: 3–5 minute full-song music videos; a performance line and a narrative line in parallel, or only one of them; also deliver a 30-second chorus cut.
- Not applicable: 30–90 second beat-synced fast cuts → `beatSyncedMontage.md`; primarily lyric subtitles and typography → `lyricVideo.md`; stage recordings → use live multi-camera editing.
- **One-sentence test: does the picture follow the verse, chorus, and interlude structure of the song?**

## 2. Must-ask before starting

One at a time.

1. Does the singer appear on camera? Is there a fixed image that must be maintained?—this determines whether to make a singer board.
2. Tell a story, or focus on performance and atmosphere? What is the ratio of the two lines?
3. How many scenes and how many looks?
4. What is the single visual symbol that runs through the whole film?

If they cannot answer, settle on conservative values: full-song long version + 30-second chorus cut, one visual symbol; for story versus performance focus, give two versions to choose from, and explain that they can be overridden.

## 3. Specifications

| Item | Long version (full song) | Short version (chorus cut) |
|---|---|---|
| Duration | Follows the song, usually 3–5 minutes | 30 seconds |
| Single-shot duration | Performance shots 8–15 seconds, narrative shots 4–8 seconds | 4–8 seconds |
| Lip-sync shots | One line per shot, cut by lyric phrase | Only the strongest chorus line |
| Lyric subtitles | Added in post, fixed position throughout | Same as left |
| Clip count | Split by the chosen model's per-request limit; cut points land on musical phrases | Same as left |

## 4. Structure

The long version follows the song, six sections matching six song sections; 240-second baseline, converted proportionally to the song's actual length:

| Section | Duration | Proportion | What this section must accomplish |
|---|---|---|---|
| Intro | 0–12 s | 0–5% | Establish the world and plant one visual symbol (only one) |
| Verse 1 | 12–60 s | 5–25% | Character and situation; the narrative starts moving |
| Chorus 1 | 60–108 s | 25–45% | Emotional peak; the film's first memorable image |
| Verse 2 / interlude | 108–156 s | 45–65% | Turn, negative space, or scene change; add one layer of information |
| Chorus 2 | 156–204 s | 65–85% | Stronger than the first: at least one level up in shot size, light, action, or scale |
| Outro | 204–240 s | 85–100% | Return to the opening symbol and close |

30-second short version, four sections: intro 0–3 (one symbol or one subtitle), verse 3–9 (establish the person and place), chorus 9–24 (the strongest line, repeated twice, with the image escalating once), outro 24–30 seconds (freeze on the symbol, no fade out).

Three hard constraints: the chorus escalates the image at least once; the same symbol appears at least twice (once is decoration, twice is structure); the ratio of performance line to narrative line is fixed in advance and written in the first row of the storyboard table.

## 5. Asset list

| Asset | Needed? | Board? | Acceptance standard |
|---|---|---|---|
| Singer | Required if on camera | Yes | One board per outfit; write one separate line for makeup |
| Scenes | Required | Yes | 3–5 locations matching emotional sections, not piled up for "looking good" |
| Symbol prop | Required | Yes | Exactly one, running through the film, same shape and color across scenes |
| Band / dancers | As needed | Yes | People in the same frame are distinguishable at a glance |
| Lyric text | Required | No | Original text; do not translate, rewrite, or change punctuation |

If the singer's face drifts, the whole film falls apart; if the symbol looks different in every scene, the structure is gone. Lyrics, song title, and subtitles are always added in post and do not go into generation.

## 6. Methodology calls

The following files are all under `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and screenwriting](../../methods/storyDevelopment.md) 2, 5 (when the narrative line has conflict) | Cut content by song section, not by plot; mark each section's timecode, emotional value, and whether it belongs to the performance or narrative line |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1–7 | Make the singer board (one per outfit) + symbol board first; define the costume table by section for outfit changes |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2, 7, 9; [Sound](../../methods/sound.md) 1, 6; [Performance and action](../../methods/actingAndMovement.md) 6; [Structure rules/minimax_h3](../../methods/formatRules/minimaxH3.md) 6 | One line per shot; lip-sync shots are separate shots; write only the line to be sung in that shot into the prompt, not the whole song; for shots with no vocals write "lips closed throughout" |
| S5 | [Generation and revision](../../methods/generationAndRevision.md); [Sound](../../methods/sound.md) 1 | If the model cannot sing well: record the song track first, turn off generated audio for lip-sync shots, write mouth shapes against the track, and lay the track in post |
| S6 | [Sound](../../methods/sound.md) 6, 9 | Align strictly to the song; prefer a slightly shorter image over running past a musical phrase |

Seedance or MiniMax H3: for many lip-sync shots and audio-visual sync, prefer H3; for long takes and high demands on space and light, use Seedance. Use only one format per film.

Not used in this category: script and narration.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Set the performance/narrative ratio, duration, and versions | Specification table |
| S1 | Song section table: timecode, emotion, performance/narrative assignment, symbol appearances | Song section table |
| S2 | Singer looks and symbol props first, scenes second | Asset table + costume table |
| S3 | Singer board + symbol board + scene boards | Adopted assets |
| S4 | Prompts with one line per shot; separate lip-sync shots from narrative shots | Storyboard prompts |
| S5 | Performance line first (lip-sync must match), then the narrative line; finish the same look in one batch | Adopted segments |
| S6 | Align to the song, lyric subtitles | Final film |
| S7 | Long version + chorus cut + vertical version acceptance | Delivery package |

## 8. Acceptance checklist

- [ ] The long version's six visual sections match the six song sections, and each section's first cut lands on that section's first beat
- [ ] The 30-second short version has four sections, with the chorus taking 15 seconds
- [ ] The second chorus is clearly escalated from the first
- [ ] The visual symbol appears at least twice, echoing at the beginning and end
- [ ] Shots with singing have matching lip-sync, and shots without vocals have closed mouths
- [ ] One outfit appears in only one section
- [ ] Lyric subtitles are unchanged word for word, in a fixed position throughout

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The picture has nothing to do with the song, it just looks good | Not arranged by song section | Give events to verses, emotion to choruses, turns to interludes |
| The chorus has no peak | The two choruses are the same | Escalate at least one of shot size, light, or action scale |
| Outfit changes are chaotic | No costume table | Define a costume table by section |
| Lip-sync does not match | Multiple lines packed into one shot | Split by lyric phrase, one line per shot; record the track before singing shots |
| Vertical version is a direct crop of horizontal | Not reframed | Recompose for vertical |
| The symbol prop looks different in every scene | Redescribed for every scene | Make one symbol board and only reference it in each shot; do not rewrite its appearance |
| Generated location sound fights the song | Generated audio not handled in the final film | Use the master as the main track; keep generated location sound only in interludes or negative space |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to the actual case.

- Request: "I wrote a song called 《末班车》 ("Last Bus"), I sing it myself, and I want to make a music video. I won't appear on camera."
- Settled values: the singer does not appear; the protagonist is an original character; 70% narrative, 30% atmosphere; 4-minute full song + 30-second chorus cut; the visual symbol is "a folded bus ticket".
- One sentence: with the sound off, you can see that someone finally gets off the bus; with the picture off, the song is still complete.

Song section table (S1 output):

| Song section | Time | Emotion | Assignment | Picture |
|---|---|---|---|---|
| Intro | 0–12 s | Cold | Atmosphere | A rainy night bus stop; a folded bus ticket stuck in a gap in an advertising board (symbol first appearance) |
| Verse 1 | 12–60 s | Pressed down | Narrative | She takes the last bus every night, folding the ticket over and over in her hand |
| Chorus 1 | 60–108 s | Burst | Narrative | The bus stops at the stop where she should get off; she does not |
| Verse 2 | 108–156 s | Turn | Narrative | The terminus; the driver turns off the engine; only she is left in the bus |
| Chorus 2 | 156–204 s | More intense | Narrative | Dawn; she steps off the bus at the same station—shot size rises from medium close-up to extreme wide, light goes from night to day |
| Outro | 204–240 s | Close | Atmosphere | She tucks the bus ticket into a book (symbol second appearance) |

The protagonist does not sing, and there are no lip-sync shots in the film: each prompt says "no dialogue, lips closed throughout"; the final soundtrack uses the master, and lyric subtitles are added in post.

The most common mistake: the second chorus is the same medium close-up inside the bus as the first. Chorus 2 must escalate at least one thing: shot size, light, or scene scale.
