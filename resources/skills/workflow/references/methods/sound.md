# Sound

The sound written into video prompts at S4, and the dubbing, sound effects, score, and subtitles at S6. How a line is performed is not covered here.

## 1. Generated audio is on by default

The project `AGENTS.md` production preferences turn on same-pass audio for video by default. On does not mean unwritten: still write room tone, sound events with seconds, and positive diegetic-sound wording—`Only on-location ambience and diegetic sound: ...`—and keep the audio block. Turn audio off temporarily only for a singing shot, as failure handling, not the default (the model cannot sing well, lips do not match, or it refuses): record the vocal track first → turn off generated audio for this shot → write lip movement to the recorded track → lay the track in post. Before turning it off, state which shots are affected, why, and what will make sound in that segment afterwards.

MiniMax H3 states the absence of a non-diegetic score with `non_diegetic_music: N/A`; that key belongs to `references/methods/formatRules/minimaxH3.md`.

## 2. Four layers: room tone, events, distance, ending

A sound paragraph must be tickable item by item:

- **Room tone is a list of sources**: fluorescent tube hum, room low frequency, rain on the roof. Only named sources let the model fill it; "quiet" yields emptiness.
- **At least three sound events with seconds**, each at a specific moment, one audible event per item, separated by semicolons, in time order.
- **Three distance layers**: footsteps down the corridor far away, a chair creaking at mid distance, breathing close to the body. With only one layer the sound sits on the viewer's face.
- **The whole film has only one "loudest moment"**, landing on the second where the action is.
- **The ending states how sound recedes**: "all sound recedes to nothing but rain and breathing".

## 3. Sound and picture share one clock

Sound seconds come from the same source as the action timeline: a drip written at 15.7 seconds falls at 15.7 seconds on screen; when they do not match, the audience hears and sees two different things. Every silence fits one of three functions—**evaluating, deciding, refusing to answer** ("this silence is an evaluation: he swallows the answer and then speaks"). Cut any silence that does not fit a function; it looks like a dropped frame.

## 4. Voice identity: one voice block, unchanged across shots

Every character with dialogue has **one and only one voice block**, one or two sentences, identical word for word in every shot. Pitch, accent, and pace must not change from shot to shot—if the same character's voice changes across three scenes, the audience hears a different person. The block states age and origin/accent, pitch and timbre, speech rate and manner of speaking, and emotional temperament including how it changes under pressure (for example: "A local-accented male voice in his thirties. Fairly low and slightly hoarse; speaks slowly and often trails off at the end of a sentence; usually holds his emotions down, but when pushed he becomes even quieter and slower.").

The performance section writes how speaking plays in the scene (rhythm changes, whispering, stopping halfway); the voice block locks the voice itself, and the two do not fight. Adding "says angrily" to a line conflicts with the voice block—write emotion in the performance section, not the voice block. A character who appears but does not speak gets no voice block.

## 5. Dialogue discipline

The dialogue block states four facts: **who speaks, in what time window, who stays silent, and how the mix makes room**.

- Speaker and time window: "A (0.5–2.0 s, left half of frame)".
- **Say only the line in quotation marks**: verbatim from the script; outside the dialogue there is only breathing and room sound. Do not write "hey" or "wait" that would add words the script does not have.
- **People who are not speaking keep their lips still**, with only breathing and blinking, closed between lines.
- If a shot starts speaking immediately, the first syllable comes within 0.3 seconds after the action begins (the 0.5-second editing margin at each end does not count, so the first line falls at 0.5–0.8 seconds at the earliest); when resonance is needed, leave more than 1 second before and after the line. If the first two seconds are all action, the line gets squeezed into the later part and truncated.
- **One line per shot**, one split point per speaker, with the answer in the next shot. Overlapping speech is allowed; keep keywords clean.
- Write one actionable mixing sentence ("ambience makes way under the dialogue; the voice is close and clean"), then choose one of three acoustic spaces: coming through a door / close to the mic with almost no room / a short reverb with a large space.
- Dialogue keeps its original language and text: no translation, no on-screen subtitles, lip-synced.
- To carry the previous shot's dialogue for continuity, use it only as sound context and do not name people or objects—named things get drawn.

## 6. Score and music

Shot prompts write on-location ambience, diegetic sound, and in-frame voices; score is added in post at S6, and prompts state "music added in post". When an in-frame source plays (radio, street musician), write it in sound events as sourced sound and keep score separate; use `Only on-location ambience and diegetic sound: ...` for the rest. When score counts as this shot's storytelling (beat cuts, music video, lyric version), set the track and beat points at project level; in the shot write only how action aligns to the beat and do not let the model compose. Music sources and TTS voices are recorded as workflow preferences in the project `AGENTS.md`; ask when not set. MiniMax H3's `non_diegetic_music: N/A` syntax is owned by `references/methods/formatRules/minimaxH3.md`.

## 7. How script sound markers become sound

| Script marker | How to write it in the prompt |
|---|---|
| Character dialogue | Dialogue block: speaker, time window, original text; others keep their lips still |
| `voice-over` (off-screen voice) | State that the speaker is not in frame; visible characters keep their lips closed |
| `narration` / `inner voice` | Not generated with the video by default; added in post at S6; characters in frame keep their lips closed |
| `read-aloud text` (letter reading) | The picture shows the document or letter and the voice is added in post; do not let the model read it |
| `system voice` (system audio) | Write it into the timeline as a sound event ("at 3.2 s a broadcast chime sounds") |
| `on-screen text` | Goes into the picture description, keeping the original text in quotation marks |

## 8. Ready-to-use wording

**Audio block** (laid out item by item by material, with time points as they actually are in this shot): room tone as a list of sources; timed sound events with seconds in time order, one per item; the single loudest moment on its second; three distance layers from far to close; ending receding to the remaining sources; and `Only on-location ambience and diegetic sound: [named sources and timed events]; music added in post.`

**Ending constants** (choose one per shot and paste verbatim):

- `Only on-location ambience and diegetic sound: room tone, timed effects, and breath; music added in post.`
- `Everything except the written dialogue is on-location sync sound; music added in post.`
- `Only the written dialogue is spoken; all other sound is on-location ambience and diegetic sound; music added in post.`

## 9. S6: dubbing, sound effects, subtitles

- **Voice before lips**: with external dubbing or TTS, fix the voice duration first, then write the action timeline to the speech rhythm; if lips do not match, rerun only this clip, not the whole segment.
- With native audio, S6 adds only what generation does not have: narration, inner voice, letter reading, score, reinforced sound effects.
- Sound effects mark impact points and rule triggers; loudness is uniform across the film, dialogue always above music and ambience. Realistic short drama relies on on-location sync sound and dialogue duels, holding effects and score for reversals, conflict peaks, or episode-end cuts; comic drama leans on voice tension, score entries at emotional turns, and high-frequency reaction sounds (a heartbeat stopping, a weapon leaving its sheath, a frozen-frame accent). Mixing `inner voice` and `narration`, give one slightly more close-mic or spatial feel so the ear can separate in-frame speech from inner monologue.
- Keep subtitles away from bottom and right edges; in narrative films subtitles carry dialogue only, not world-building explanations.
