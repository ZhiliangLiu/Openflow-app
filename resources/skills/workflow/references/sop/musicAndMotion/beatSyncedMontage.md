# Beat-synced montage

Cut a batch of material or generated shots to one strongly rhythmic song. Test: with the sound off, the cuts still feel like they land on the drum; with the sound on, every hit matches the on-screen action. Passing only one makes it a video with music.

## Applies / does not apply

- Applies: a material batch or generated batch paired with one rhythmic song, cut to the beat; short version about 30 seconds, long version about 90 seconds; highlight reels, travel films, product quick-cuts and character montages.
- Does not apply: a narrative line needing characters and causality → `references/sop/musicAndMotion/trailer.md`; a full song with lip sync → `references/sop/musicAndMotion/musicVideo.md`; pure typography → `references/sop/musicAndMotion/lyricVideo.md`; fan works from game and animation material → `references/sop/gamingAndAnime/fanEdit.md`.
- Have the song first, then the film. In reverse, cut points forever fall in the gaps between beats.
- If you only need editing and no generation at all, state the boundary per `references/sopRouting.md`.

## Must ask before starting

1. Is the music decided? — if not, choose the song first and measure tempo (BPM) and the position of the first beat.
2. Where does the material come from: how many minutes on hand, how much is usable, or does it need to be generated? — determines how dense the cutting can be.
3. Cut on every beat, or every four beats? — decides shot density.
4. Short version (about 30 seconds) or long version (about 90 seconds)? — decides the cut grid and how much material is needed.

Conservative defaults if unanswered: the 30-second short version, cutting every 2 beats in the main segment. State they can be overridden. If the creative direction cannot be drawn out, offer two versions to choose from.

## What makes it work

- It is an arithmetic problem: shot count = total beats ÷ beats per shot, and the usable material needs several alternatives per action (roughly three times the shot count). If the material is insufficient, cut every 4 beats instead of forcing speed changes or frame dropping.
- Structure: First hit → Establish → Main segment → Accelerate → Ending. First hit opens on the most intense frame or a hard cut, with the hit landing within the first 2 seconds; Establish cuts every 2 or 4 beats and says what there is; Main segment cuts every 1–2 beats for the densest emotion; Accelerate steps through half and quarter beats; Ending gives the last hit plus a short freeze and no fade-out.
- Hard constraints: every shot boundary lands on an integer beat so cuts stay on tempo; leave a weak stretch after the main segment to give the next hit room; the same action never appears twice and the same frame is never reused so repetition is not noticed; accelerated half-beat shots use only medium close-ups and close-ups because wide shots read as nothing. If materials are short, cut every 4 beats instead of forcing speed changes or frame dropping, because stretching looks wrong.
- Measure tempo against the real drum hits, not a software guess that can halve or double it. Keep full-frame impacts (flash white, screen shake, negative frames) to a few strongest hits, or the film feels shaky. Rotate shot sizes and leave breathing room so the montage does not become monotonous and rushed.
- Pin sound effects to on-screen actions, not to the drum, and halve sound effects in drum-dense segments so hits do not double up. Captions, lyric text and titles are composited in post because generated text is unreliable.
- Methods: [asset design](references/methods/assetDesign.md), [shot design](references/methods/shotDesign.md), [performance and action](references/methods/actingAndMovement.md), [light and color](references/methods/lightingAndColor.md), [prompt writing](references/methods/promptWriting.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- When generating material, one segment generates only one action or one picture because editing creates density, not generation; short 1–4 beat cuts are editing, not generation. Each piece of material needs a clear action start and end so beats have distinct content; "one action per beat" means content stepping, not shaking the whole picture.
- Pickup shots copy the color temperature, brightness and texture of the existing material, and the material library is tagged by action, shot size, brightness and color so pickups cut in cleanly.
- Make a subject sheet only when the same subject appears repeatedly in generated material; do not create assets for things that appear once.
- Pitfalls: the same action appears twice or the same frame is reused → keep each piece to one action with a clear start and end so beats have distinct content; wide shots in accelerated half-beat cuts read as nothing → use only medium close-ups and close-ups; full-frame impacts on every hit feel shaky → keep them to the few strongest hits; sound effects pinned to the drum double up → pin them to on-screen actions and halve them in drum-dense segments.

## Assets and reference sheets

The core assets are the song structure (tempo, first beat, section boundaries, strongest hit), a tagged material library with several alternatives per action, a beat-number cut list running through the whole film, and a sound-effect list.
