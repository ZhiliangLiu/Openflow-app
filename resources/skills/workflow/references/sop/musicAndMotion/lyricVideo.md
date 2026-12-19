# Lyric video

The picture's subject is the text itself: no actors, no scenes. Type size, weight and the way words appear are the shot size and camera movement. Test: pause on any frame and the text is legible, lines up, and stays inside the frame.

## Applies / does not apply

- Applies: an official lyric video for a song; a chorus clip before release (15–30 seconds); vertical lyric cards; multi-ratio derivatives of the same song.
- Does not apply: actor performance and narrative → `musicVideo.md`; lip sync needed → `musicVideo.md`; footage cut to the beat → `beatSyncedMontage.md`; brand title sequence → `titleSequence.md`.
- Filling the whole screen with a verse in one go is not design. Words lead; motion is punctuation.

## Must ask before starting

1. The whole song or one chorus clip? — decides duration and typography workload.
2. How many ratios? — each is re-laid out, not scaled.
3. Bilingual subtitles or one language? — decides line rows and layout.
4. Which few keywords should the chorus hit hardest? — decides emphasis levels.

If the answer is unclear, use one 27-second vertical chorus clip in one language and lay out the whole song separately. If the creative direction cannot be drawn out, offer two versions to choose from. State that defaults can be overridden.

## What makes it work

- Song duration: a chorus clip is 15–30 seconds; a whole song follows the track, usually 3–5 minutes. The text is laid out one or two rows per screen.
- Chorus clip: Title hold → Verse line by line → Chorus word by word → Last line hold. The title and artist sit small and held; verse lines appear one row at a time at stable size; chorus keywords enlarge and may invert or slam so the chorus lands; the last row holds at least 1.5 seconds and ends on the last beat.
- Whole song: Intro title small and held → Verse line by line → Chorus keywords enlarged → Interlude negative space or one word → Chorus two stronger → Outro last row holds.
- Hard constraints: lock the words and word-by-word timecodes against the waveform before designing because layout is built on exact word timing; keep one to two rows per screen so each line can be read in time; use only three emphasis levels (whisper, normal, chorus accent) so the chorus accent stays clear; every text entry leads the vocal slightly—appearing later than the voice is the main amateur tell.
- Break a long line at punctuation or before conjunctions so it stays readable rather than shrinking it. If a fast song would flash single words faster than they can be read, switch to full-line karaoke with the current word highlighted.
- Shared reference-sheet, lighting, prompt and sound rules follow [asset design](../../methods/assetDesign.md), [light and color](../../methods/lightingAndColor.md), [prompt writing](../../methods/promptWriting.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- Text never goes to the model: song title, lyrics and corner tags are always laid in post because the model cannot keep words and timing exact. Generation only makes background texture (grain, paper fibre, light spots, insert shots), one element per clip, with loops made separately.
- Keep the background description constant across sections so it does not drift; use one layer of texture rather than "a sense of picture" and one layer of light so highlights do not eat the text. If the background is busy, darken it and add a dark backing or drop shadow so the words stay readable.
- Auto-transcription is often half a beat late; verify every word against the waveform and never use raw auto timecodes.
- Use a bolder typeface over patterns because thin type over a busy pattern is unreadable. Bilingual subtitles get one row per language and split the screen when too wide rather than squeezing four rows into frame.
- Lay out each ratio separately—vertical has its own safe area and is not a scaled or cropped horizontal—so edge text is not pressed against platform UI. The cover frame is the first frame of the picture so the thumbnail shows the lyric design.

## Assets and reference sheets

No character or scene sheets are needed; the assets are the original lyrics unchanged (punctuation, capitalization and repeated sections intact), a word-by-word timecode table verified against the waveform, one typeface family, a restrained palette, background clips and the cover first frame.
