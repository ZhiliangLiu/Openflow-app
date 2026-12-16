# Sound

The sound written into video prompts at S4, and the dubbing, sound effects, score and subtitles at S6. How a line is performed is not covered here.

## 1. Generated audio is on by default

The project `AGENTS.md` production preferences turn on same-pass audio for video by default. On does not mean unwritten: still write room tone, sound events with seconds and "no score" in the prompt, and do not drop the audio block because it is on by default.

Turn it off temporarily only for a singing shot, and that is failure handling, not the default: the model cannot sing well, the lips do not match or it refuses. Record the vocal track first → turn off generated audio for this shot → write lip movement to the recorded track → lay the track in post.

Before turning it off, state which shots are affected, why, and what will make sound in that segment afterwards.

## 2. Four layers: room tone, events, distance, ending

A sound paragraph must be written so it can be ticked off item by item:

- **Room tone is a list of sources**: fluorescent tube hum, room low frequency, rain on the roof. Only with sources named can the model fill it; write "quiet" and you get emptiness.
- **At least three sound events with seconds**, each at a specific moment, one audible event per item, separated by semicolons, with the order being the time order.
- **Three distance layers**: footsteps down the corridor far away, the creak of a chair at mid distance, breathing close to the body. Write only one layer and the sound sits on the viewer's face.
- **The whole film has only one "loudest moment"**, landing on the second where the action is.
- **The ending states how the sound recedes**: "all sound recedes to nothing but rain and breathing".

## 3. Sound and picture share one clock

Sound seconds come from the same source as the action timeline: if a drip is written at 15.7 seconds, the drop falls at 15.7 seconds on screen. When the two do not match, what the audience hears and what it sees are two different things.

Every silence must fit one of three functions: **evaluating, deciding, refusing to answer** ("this silence is an evaluation: he swallows the answer and then speaks"). Cut any silence that does not fit a function, otherwise it looks like a dropped frame.

## 4. Voice identity: one voice block, unchanged across shots

Every character with dialogue has **one and only one voice block**, one or two sentences, identical word for word in every shot. Pitch, accent and pace must not change from shot to shot — if the same character's voice changes across three scenes, the audience immediately hears a different person. Four items are present:

```text
[Age]-year-old [origin / accent]. [Pitch and timbre]; [speech rate and manner of speaking]; [emotional temperament, and how it changes under pressure].
```

> A local-accented male voice in his thirties. Fairly low and slightly hoarse; speaks slowly and often trails off at the end of a sentence; usually holds his emotions down, but when pushed he becomes even quieter and slower.

Division of labour: the performance section writes "how speaking plays in the scene" (rhythm changes, whispering, stopping halfway); the voice block locks "the voice itself", and the two do not fight. Adding "says angrily" to a line conflicts with the voice block — write emotion into the performance section, not the voice block. A character who appears but does not speak gets no voice block.

## 5. Dialogue discipline

The dialogue block states four facts: **who speaks, in what time window, who stays silent, and how the mix makes room**.

- Speaker and time window: "A (0.5–2.0 s, left half of frame)".
- **Say only the line in quotation marks**: verbatim from the script; outside the dialogue there is only breathing and room sound. Do not write "hey" or "wait" that would add words the script does not have.
- **People who are not speaking keep their lips still**, with only breathing and blinking, closed between lines.
- If a shot starts speaking immediately, the first syllable comes within 0.3 seconds after the action begins (the 0.5-second editing margin at each end of the clip does not count, so the first line of a clip falls at 0.5–0.8 seconds at the earliest); when resonance is needed, leave more than 1 second before and after the line. If the first two seconds are all action, the line gets squeezed into the later part and truncated.
- **One line per shot**, one split point per speaker, with the answer in the next shot. Overlapping speech is allowed; keep the keywords clean.
- Write one actionable mixing sentence: "ambience makes way under the dialogue; the voice is close and clean", then choose one of three acoustic spaces: coming through a door / close to the mic with almost no room / a short reverb with a large space.
- Dialogue keeps its original language and text: no translation, no on-screen subtitles, lip-synced.
- To carry the previous shot's dialogue for continuity, use it only as sound context and do not name people or objects — named things get drawn.

## 6. Score

- **Do not write score in shot prompts by default**; write only on-location sound and in-frame voices. The score is laid uniformly at S6; write "music added in post".
- When there is an in-frame sound source (a radio, a street musician), write the "sourced sound" and the "score" separately: sourced sound goes into the sound events, and the score is still not written.
- When the score counts as this shot's storytelling (beat cuts, MV, lyric version), set the track and beat points at project level; in the shot, write only how action aligns to the beat and do not let the model compose.
- Music sources and TTS voices are set in the project `AGENTS.md` production preferences; ask when they are not set.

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

**Audio block** (laid out item by item by material, with time points written as they actually are in this shot):

```text
Room tone: rain on the roof, low frequency of the wooden cabin structure, fluorescent tube current, a dog barking twice in the distance and stopping.
0.8 s Wind presses the window paper with a knock; 3.2 s A car in the distance rolls over wet stone; 7.6 s The water line at the eave breaks;
12.0 s The wet coat rubs against the chair back; 15.7 s A drop hits the center of the puddle on the table;
21.4 s The loudest moment in the film: the door is kicked open.
Distance: rain and voices on the street far away, fabric and chair wood at mid distance, breathing close to the body.
Ending: all sound recedes to nothing but rain and breathing. On-location sound and in-frame voices only; music added in post.
```

**Ending constants** (choose one per shot and paste verbatim):

- `No dialogue, no music, on-location ambience only.`
- `Everything except the written dialogue is on-location sync sound; music added in post.`
- `No voices except the dialogue.`

## 9. S6: dubbing, sound effects, subtitles

- **Voice before lips**: when using external dubbing or TTS, fix the voice duration first, then write the action timeline to the speech rhythm; if the lips do not match, rerun only this clip, not the whole segment.
- With native audio, S6 adds only what generation does not have: narration, inner voice, letter reading, score, reinforced sound effects.
- Sound effects mark impact points and rule triggers; loudness is uniform across the film, and dialogue always sits above music and ambience. Realistic short dramas rely mainly on on-location sync sound and dialogue duels, with sound effects and score held back to land at reversals, conflict peaks or the episode-end cut; comic dramas rely more on voice tension, score entries at emotional turns and high-frequency action reaction sounds (a heartbeat stopping, a weapon leaving its sheath, a frozen-frame accent) to hold up the picture's impact, and when mixing `inner voice` and `narration`, give one a little more close-mic or spatial feel so the ear can tell in-frame speech from inner monologue.
- Keep subtitles away from the bottom and right edges of the frame and never cover faces; in narrative films subtitles carry dialogue only, not world-building explanations.

## 10. Common failures

| Symptom | Cause | Fix |
|---|---|---|
| Voice drift across shots | The voice block was rewritten with synonyms | Freeze the voice block word for word; changing one word counts as a failure |
| Ambience does not match across shots | Each shot writes its own atmosphere | One shared atmosphere laid over a continuous room tone |
| One flat room tone for the whole film, and silence where something should sound | The four layers are incomplete | Add sound events and the three distance layers |
| Someone who should not speak moves their lips | Did not write that the others keep their lips still | State who stays silent in every dialogue block |
| An extra line appears that nobody wrote | Letting the model improvise | "Say only the line in quotation marks" |
| Dialogue truncated | Too much action at the start | Start speaking within 0.3 s, or split the shot |
| Wanted a radio and got score | Sourced sound and score were not separated | Put sourced sound into sound events and write the score as "added in post" |
| Mouths out of sync, refuses to sing | The model cannot sing | Record the track first, turn off generated audio, lock lip movement, lay the track in post |
