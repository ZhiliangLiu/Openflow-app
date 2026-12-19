# Music video

Pair a complete song with a set of images. Test: with the sound off, the picture is still a film; with the picture off, the song is still complete. If only one side holds up, it is an illustration or a soundtrack.

## Applies / does not apply

- Applies: full-song music videos, usually a few minutes long, with a performance line and a narrative line in parallel or either one alone; also a short chorus cut.
- Does not apply: fast beat-synced cuts → `beatSyncedMontage.md`; lyrics and typography as the subject → `lyricVideo.md`; stage recordings → live multi-camera editing, not this SOP.
- Structure check: does the picture follow the song's verse, chorus and interlude structure?

## Must ask before starting

1. Does the singer appear on camera, and which fixed image must be maintained? — decides whether a singer sheet is needed.
2. Story, performance atmosphere, or both, and in what ratio? — decides how the two lines share the song sections.
3. How many scenes and how many looks? — decides scene and costume sheets.
4. What single visual symbol runs through the whole film? — decides the image that echoes at the opening and close.

If there is no answer, use the full-song long version plus a short chorus cut, one visual symbol, and equal story/performance attention; if the direction between story and performance cannot be drawn out, offer two versions to choose from. State that defaults can be overridden.

## What makes it work

- The song's sections are the structure. Long version: Intro → Verse 1 → Chorus 1 → Verse 2 / interlude → Chorus 2 → Outro. Intro establishes the world and plants one symbol; the verse starts the narrative; chorus 1 is the first emotional peak and memorable image; verse 2 or interlude turns or adds information; chorus 2 escalates at least one of shot size, light, action or scale; outro returns to the opening symbol and closes.
- Short chorus cut: Intro → Verse → Chorus → Outro. The strongest chorus line repeats with the image escalating once; the outro freezes on the symbol without a fade.
- Hard constraints: the chorus images escalate in shot size, light, action or scale so the song's peak has a lift; the same symbol appears at least twice (once is decoration, twice is structure); the performance/narrative ratio is fixed in advance and written in the first storyboard row; one outfit belongs to one section so changes read as section markers.
- Do not just make pretty images unrelated to the song: give events to verses, emotion to choruses and turns to interludes so the picture follows the song's emotional shape.
- Shared writing, reference-sheet, performance and sound rules follow [story and screenwriting](../../methods/storyDevelopment.md), [asset design](../../methods/assetDesign.md), [performance and action](../../methods/actingAndMovement.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- If the singer's face drifts, the whole film falls apart, so keep one singer sheet per outfit and write makeup as a separate line.
- A symbol prop redescribed in every scene changes shape and color; make one symbol sheet, reference it in every shot, and do not rewrite its appearance.
- Lyrics, song title and subtitles are always added in post and never go into generation because generated text is unreliable and can alter the words.
- Lip sync: split by lyric phrase and keep one line per shot because multiple lines in one shot make matching impossible; put only the line sung in that shot into the prompt, not the whole song; shots with no vocals say "lips closed throughout"; keep lip-sync shots separate from narrative shots. If the model cannot sing well, record the song track first, turn off generated audio for lip-sync shots, write mouth shapes against the track, and lay the track in post.
- Model choice: with many lip-sync shots and audio-visual sync, prefer MiniMax H3; for long takes or high demands on space and light, use Seedance; use only one format per film.
- Use the mastered song as the main track so generated location sound does not fight it; keep generated location sound only in interludes or negative space. Recompose the vertical version rather than cropping the horizontal, because cropping cuts subjects.

## Assets and reference sheets

Reference sheets are needed for the singer when on camera (one per outfit, separate makeup line), the single symbol prop, and the recurring scenes; band or dancers need a sheet only when people share the frame and must stay distinguishable.
