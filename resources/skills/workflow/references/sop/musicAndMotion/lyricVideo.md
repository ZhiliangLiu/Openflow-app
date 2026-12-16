# Lyric video

The picture's subject is **the text itself**: no actors, no scenes; type size, weight and the way text appears are the shot size and camera movement. The test: pause on any frame and the text is legible, the words line up, and nothing goes out of bounds.

## 1. When it applies / when it does not

- Applies: an official lyric video for a song; a chorus clip before release (15–30 s); vertical lyric cards; multi-ratio derivatives of the same song.
- Does not apply: actor performance and narrative → `musicVideo.md`; lip-sync needed → `musicVideo.md`; footage cut to the beat → `beatSyncedMontage.md`; brand title sequence → `titleSequence.md`.
- **Bottom line: filling the whole screen with the verse in one go is not design.** The words are the lead; motion is punctuation.

## 2. Must-ask questions before starting

One at a time.

1. The whole song or one chorus clip? — Decides duration and the typography workload.
2. How many ratios? — Each is re-laid out, not scaled.
3. Do you want bilingual subtitles?
4. Which two or three keywords should the chorus hit hardest? — Decides the emphasis levels.

If the answer is "you decide", settle on: one 27-second chorus clip, vertical, single language, with the whole song laid out separately, and state that these can be overruled.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Chorus clip | 15–30 s; about 27 s at 100 BPM | One clip covers only one chorus |
| Whole song | Follows the song, usually 3–5 min | |
| Type height | Word mode 18–28% of frame height (vertical), 22–32% (horizontal); line mode 6–8% / 7–9% | Do not change tier within one video |
| Line width | Vertical ≤ 24 characters; horizontal ≤ 20 characters | |
| Entry lead | 1–2 frames for hard-cut text; 3–5 frames for slide-in and scale | Appearing later than the vocal is the number one source of amateur feel |
| Contrast | Text to background ≥ 4.5:1; over footage ≥ 7:1 | If short, add a 20–30% black backing or drop shadow |
| Safe area | Vertical text within 8–88% horizontally and 15–75% vertically; 5% margin horizontal; 6% square | Keep edge text from being pressed |
| Lyrics and layout | Do not change a word of the lyrics; keep punctuation, capitalisation and repeated sections intact | |

## 4. Structure

27-second chorus clip baseline (100 BPM, 11 bars):

| Section | Duration | Share | What the text must do |
|---|---|---|---|
| Hold the title | 0–2.4 s | 0–9% | Song title and artist, small type, held |
| Verse line by line | 2.4–12 s | 9–44.4% | One line per row, appearing line by line; stable type size |
| Chorus word by word | 12–21.6 s | 44.4–80% | Keywords enlarged to 1.6–2×, allowed to change colour, invert or slam down |
| Hold the last line | 21.6–27 s | 80–100% | The last row holds for a full 1.5 s and ends on the last beat |

The whole song follows the song's sections: intro (title in small type, held) → verse (line by line) → chorus (keywords enlarged) → interlude (negative space, or a single word) → chorus two (stronger than the first) → outro (the last row holds at least 1.5 s).

Three hard constraints: lock the words first, then design (lay out only after word-by-word timecodes are verified); one to two rows per screen; only three emphasis levels — 0.5× (whisper), 1× (normal), 1.6–2× (chorus accent).

## 5. Asset list

| Asset | Needed | Note |
|---|---|---|
| Original lyrics | Required | Not one word changed; keep punctuation, capitalisation and repeated sections |
| Word-by-word timecode table | Required | Word, in point, out point, emphasis level; verify against the waveform |
| Typeface | Required | Same family across ratios |
| Palette | Required | Three values: background, text colour, accent colour; no fourth |
| Background material | Unify if used | Patterns, particles, insert shots; one piece of material must not get two grades |
| Cover first frame | Required | The first frame is the cover |

**Text never goes to the model**: song title, lyrics and corner tags are always laid on in post. Generation only makes background texture (grain, paper fibre, light spots, insert shots), one element per clip, with loops made separately.

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | — | Produce the lyric timecode table + section table + emphasis grading; lock words first, design after |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1; [Light and colour](../../methods/lightingAndColor.md) 5, 6 | Establish only one visual symbol; make two key layout frames, one for the verse and one for the chorus, to confirm weight and contrast |
| S4 | [Light and colour](../../methods/lightingAndColor.md) 4; [Prompt writing](../../methods/promptWriting.md) 2, 4 | Write prompts only for background material; the background needs only one layer of texture, not "a sense of picture"; one layer of light only, and do not let highlights eat the text; write the background description as a constant so it does not drift across sections |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Build the 27-second clip first to verify the pacing, then lay out the whole song; hang every entry on the same master timeline |
| S6 | [Sound](../../methods/sound.md) 6 | Use the master audio, do not process it again; subtitles share the picture's timecode |

Not used for this category: story and screenwriting, the character part of asset design, performance and movement.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix duration, ratios and one or two languages | Specifications |
| S1 | Lyric timecode table + section table + emphasis grading | Three tables |
| S2 | Inventory typefaces, palettes, background material and the cover | Asset table |
| S3 | Key layout frames (one for the verse, one for the chorus) | Key frames |
| S4 | Background material prompts | Background prompts |
| S5 | Verify with the clip → whole song; re-lay out each ratio | Finished video |
| S6 | Subtitle alignment; bilingual lines not exceeding line width | Subtitles |
| S7 | Accept each ratio separately; export the cover | Delivery package |

## 8. Acceptance checklist

- [ ] Pause on any frame: text legible, words lined up, inside the safe area
- [ ] Clip 15–30 seconds, whole song 3–5 minutes
- [ ] Contrast meets the standard, and a backing was added where it did not
- [ ] Every text entry is no later than the vocal onset
- [ ] No more than two rows per screen, with an appropriate line width
- [ ] Not one word of the lyrics changed
- [ ] Each ratio re-laid out, none scaled

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Text half a beat behind the voice | Timecodes not calibrated | Check word by word against the waveform and lead the entry by 1–5 frames |
| One line cannot be read in time | A whole sentence on screen | Split into two rows, breaking after punctuation and before conjunctions |
| Fast song fills the screen with single words | Word mode used at more than 3 words per second | Switch to full-line karaoke with the current word highlighted inside the line |
| The chorus does not hit | Same type size and animation throughout | Enlarge the keywords and add one colour inversion or slam |
| Thin type over a pattern is unreadable | Type too thin, background too busy | Use a bolder typeface and add a black backing |
| Vertical text at the edge gets pressed | Laid out with the horizontal safe area | Re-lay out for vertical |
| Bilingual subtitles squeeze into four rows | Two rows of Chinese and two of English | One row Chinese, one row English; split the screen when too wide |
| Background material steals attention from the text | The generated background is too busy | Keep one layer of texture and darken it by 20–30% |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is; the lyrics are illustrative.

- Request: "My new song is coming out; first make a lyric video for the chorus."
- Settled values: a 27-second chorus clip; vertical; single language.

Word-by-word timecode table (S1 output, chorus excerpt):

| Word | In point | Out point | Emphasis |
|---|---|---|---|
| I | 12.00 | 12.40 | 1× |
| won't | 12.40 | 12.75 | 1× |
| turn | 12.75 | 13.60 | 1.8×, inverted |
| back | 13.60 | 14.20 | 1.8×, inverted |
| now | 14.20 | 14.90 | 0.5× |

Structure applied: 0–2.4 s song title and artist in small type, held; 2.4–12 s verse, one line per row; 12–21.6 s chorus word by word, with "turn back" enlarged and slammed down; 21.6–27 s the last row holds for a full 1.5 s. Each word appears 2 frames before the vocal onset.

Background material: one layer of old paper texture with slowly drifting light spots, generated as a 5-second loop, darkened by 25%.

The most common mistake: using auto-transcription timecodes directly. Auto-transcription is often half a beat late; check word by word against the waveform.
