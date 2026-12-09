# Beat-synced montage

Two criteria: **turn off the sound and watch the picture, and the cut points still feel like they land on the drum; turn on the sound, and every hit matches the on-screen action.** Passing only one makes it "a video with music". This is an arithmetic problem: when the beat count, shot count and material volume do not match up, it cannot be cut, and it cannot be cut. Calculate first, then cut.

## 1. Applicable / not applicable

- Applicable: you already have a batch of material, or need to generate a batch of material, paired with one strongly rhythmic song and cut to the beat. Short version 30 seconds, long version 90 seconds; highlight reels, travel films, product quick-cuts and character montages all count.
- Not applicable: with a narrative line and needing to establish characters and causality → `trailer.md`; a full song needing lip-sync matching → `musicVideo.md`; pure typography → `lyricVideo.md`; fan works from game and animation material → `gamingAndAnime/fanEdit.md`.
- **Have the song first, then the film.** Reverse the order and the cut points will forever fall in the gaps between beats. If you only need editing and no generation at all, state the boundary per section 1 of `sopRouting.md`.

## 2. Must-ask before starting

One at a time.

1. **Is the music decided?** — If not, choose the song first and measure the tempo (BPM) and the position of the first beat.
2. Where does the material come from: how many minutes on hand, how much is usable, or does it need to be generated? — Determines how dense the cutting can be.
3. Do you want "cut on every beat" or "cut every 4 beats"?
4. A 30-second short version, or a 90-second long version?

If they cannot answer, settle conservative values: 30-second short version, cut every 2 beats in the main segment, and state that this can be overturned.

## 3. Specifications

| Item | Short version | Long version |
|---|---|---|
| Duration | 30 seconds | 90 seconds |
| Cut point precision | Measured error ≤ 1 frame | ≤ 1 frame |
| Single shot | Weak segment: one shot per 4 beats; strong segment: one shot per 1–2 beats; accelerated segment can go to half a beat | Same as the short version |
| Full-picture impact | Flash white, screen shake, negative frames: ≤ 3 per film, adjacent intervals ≥ 16 beats | Same as the short version |
| Volume | Peaks do not clip | Same as the short version |

## 4. Structure

| Segment | Short version | Long version | Proportion | What this segment must accomplish |
|---|---|---|---|---|
| First hit | 0–3 seconds | 0–9 seconds | 0–10% | The film's most intense frame or a hard cut without warning; the hit point lands within the first 2 seconds |
| Establish | 3–9 seconds | 9–27 seconds | 10–30% | Cut every 2 or 4 beats, finish establishing "what there is" |
| Main segment | 9–21 seconds | 27–63 seconds | 30–70% | Cut every 1–2 beats, the fullest emotion and the densest picture |
| Accelerate | 21–27 seconds | 63–81 seconds | 70–90% | Stepped progression through half beats and quarter beats |
| Ending | 27–30 seconds | 81–90 seconds | 90–100% | Last hit + freeze 0.5–1 second, no fade-out |

**Calculate the material volume first**: shot count = total beats ÷ beats per shot (example: 32 bars × 4 beats ÷ 2 beats = 64 shots); usable material ≥ shot count × 3 (three-to-one is the lower limit for being able to pick out good shots); if the material is insufficient, change to "cut every 4 beats", and do not force it with speed changes and frame dropping.

Three hard constraints: every shot boundary lands on an integer beat; leave 4–8 beats of weak segment after the main segment to give the next hit room; the same action does not appear twice, the same frame is not reused.

## 5. Asset list

| Asset | Needed | Qualification standard |
|---|---|---|
| Music | Required | Structure table: tempo, first beat time, segment boundaries, which beat the strongest hit is on |
| Material library | Required | Tagged by action, shot size, brightness, color; at least three alternatives for the same action |
| Beat point table | Required | The in-point beat number of every shot (not seconds); one table runs through the whole film — determines whether it can be re-cut |
| Sound effect list | Required | Transitions, impacts, whooshes; pin only the actions unique to the picture |
| Caption cards | As needed | Uniform font size, position and appearance method throughout the film |
| Subject assets | Only needed when generating material | Make a sheet only when the same subject appears repeatedly |

When generating material, one segment generates only one action or one picture; the editing is completed in post according to the beat point table; 1–4 beat short cuts are editing, not generation.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | — | Do not write a storyboard; write a beat point table: which beat to cut at, and to what |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 | Do not create assets for things that appear only once; make sheets only for the same subject in generated material |
| S4 | [Shot design](../../methods/shotDesign.md) 2, 4, 7; [Performance and movement](../../methods/actingAndMovement.md) 10; [Light and color](../../methods/lightingAndColor.md) 7; [Prompt writing](../../methods/promptWriting.md) 2 | Each piece of material has one clear action start and end, making beat-matching easy; pickup shots copy the color temperature, brightness and texture of the existing material; "one action per beat" means content stepping, not shaking the whole picture |
| S5 | [Generation and revision](../../methods/generationAndRevision.md) 1 | Fill in material by action: three per action, different shot sizes |
| S6 | [Sound](../../methods/sound.md) 3 | Pin sound effects to on-screen actions, not to the drum; halve the sound effects in drum-dense segments |

This category does not use: story and drama, cross-piece continuity of segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the song; measure tempo and segment boundaries | Music structure table |
| S1 | Beat point table | Beat point table |
| S2 | Inventory and tag the material library; calculate whether the material is enough | Material table + gaps |
| S3 | When generation is needed, the subject sheet | Adopted assets |
| S4 | Prompts for pickup shots or generated material | Material prompts |
| S5 | Fill in material → cut according to the beat point table | Rough cut |
| S6 | Sound effects, caption cards, loudness | Finished film |
| S7 | Section 8 checklist; back-test the cut points from the finished film | Short version + long version |

## 8. Acceptance checklist

- [ ] The tempo is measured correctly, not rendered at half or double speed
- [ ] Every shot boundary lands on an integer beat, and the accelerated segment converges in steps
- [ ] Cut points back-tested from the finished film, error ≤ 1 frame
- [ ] The first hit lands within the first 2 seconds
- [ ] Full-picture impact ≤ 3, spacing ≥ 16 beats
- [ ] No same intensity for more than 8 consecutive beats
- [ ] The same frame is not repeated, and the same action does not appear twice
- [ ] Duration and the five-segment proportions follow the table
- [ ] Pickup shots share the color temperature and brightness of the material

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| All cut points fall in the gaps between beats | Cut first, added music later | Start over: measure the beat points first, write the cut points as beat numbers |
| Feels shaky | An impact on every drum hit | Keep only 2–3 strongest hits; leave the rest to the cut points |
| Stretched by speed changes | Insufficient material | Change to "cut every 4 beats", or delete segments |
| Only fast, no breathing | No weak segment | Leave a 4–8 beat weak segment after the main segment |
| The whole film has the same shot size | Monotonous material | Rotate between wide, medium and close |
| Tempo measured at half speed | The software recognized 120 as 60 | Overlay the drum hits beat by beat to check; follow the real drum |
| You cannot tell what the accelerated segment shows | Used wide shots for half-beat shots | Below half a beat, use only medium close-ups and close-ups |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "I have 40 minutes of travel footage and want a 30-second beat-synced cut."
- Settled values: tempo 120 (2 beats per second), 60 beats in 30 seconds; all material shot by myself.
- One sentence: turn off the sound, and the cut points still feel like they land on the drum.

Beat point table (an S1 output):

| Segment | Time | Beat number | Cut method | Shot count |
|---|---|---|---|---|
| First hit | 0–3 seconds | 1–6 | Hard cut on beat 1 into the frame of the cliff dive entering the water | 1 |
| Establish | 3–9 seconds | 7–18 | Cut every 4 beats: sea, street, people | 3 |
| Main segment | 9–21 seconds | 19–42 | Cut every 2 beats; strong beats on the jump and hair flip | 12 |
| Accelerate | 21–27 seconds | 43–54 | First 4 beats: every beat; next 8 beats: every half beat | 4 + 16 |
| Ending | 27–30 seconds | 55–60 | Beat 55 last hit, freeze 1 second | 1 |

Material volume: about 37 shots, usable material at least 111 pieces; 40 minutes of material is enough, tag by action and pick.

The most easily made mistake: using a wide shot for a half-beat shot in the accelerated segment; nothing can be seen in half a second. Below half a beat, use only medium close-ups and close-ups.
