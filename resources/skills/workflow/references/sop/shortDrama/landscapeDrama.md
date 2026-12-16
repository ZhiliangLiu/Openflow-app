# Landscape short drama

A horizontal-screen series with 5–20 minutes per episode and a complete setup–development–turn–resolution inside each episode. What separates it from a vertical short drama is not the aspect ratio but whether one episode is a complete story unit.

## 1. When it applies / when it does not

- Applies: horizontal screen, 5–20 minutes per episode, in a series (a 12–24 episode mid-length drama, or a 30–80 episode landscape short drama); each episode has its own setup, development, turn and resolution, not a string of 90-second hooks.
- Does not apply: 60–90 second hook-style serials → `portraitDrama.md`; non-realistic art styles such as anime, Chinese animation or Japanese anime with 60–120 seconds per episode → `aiComicDrama.md`; non-realistic style but over 5 minutes per episode, where the episode structure follows this file and assets and picture conventions follow `aiComicDrama.md`; corporate, city and product image films → `promotionalVideos/`.
- **One-sentence test: moved to a TV and watched two episodes in a row, does the second need rewinding?** If it does, it is a stretched vertical hook drama; go back to `portraitDrama.md`. If it does not, it is a landscape short drama with self-contained episodes.

## 2. Must-ask questions before starting

One at a time, skip what you already know.

1. How long is an episode: 5–10 minutes, or 10–20 minutes? — Decides structure and cost.
2. What genre: mystery, period, costume, contemporary? — Decides narrative pacing and the asset route.
3. How many episodes for the season, and do you make the first three as a sample or the whole season? — Decides scale and schedule.
4. How is the voice produced: the model's native audio, or external dubbing? — Decides dialogue and mixing.

If you cannot get answers, fall back to conservative values: 10 minutes, 12 episodes, the first three episodes first, native audio; if the genre cannot be drawn out, give two concrete subjects to choose from, and state that these can be overruled.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Episode duration | 5–20 min, 5–10 min is the steadiest | Common episodes ≤ 20 min |
| Episode count | 12–24, or 30–80 | A first season commonly starts at 12 |
| Scenes per episode | ≤ 6, speakers per scene ≤ 5 | |
| Clip count | Episode duration ÷ the chosen model's per-generation cap, rounded up | 10 minutes is about 20 clips at a 30-second cap and about 40 at 15 seconds; split clips by scene, not by shot |

## 4. Structure

10-minute episode:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| Cold open | 0:00–0:40 | 0–6.7% | Give the consequence of something that has already happened, with the characters cleaning up; no backstory explanation |
| Setup | 0:40–2:30 | 6.7–25% | Who wants what, who blocks it, how he plans to get it; this episode's goal lands |
| First turn | 2:30–4:30 | 25–45% | The method fails or is turned against him; the goal is forced to change |
| Escalating confrontation | 4:30–7:30 | 45–75% | The opponent counters and the cost rises; the relationship turns once |
| Episode end | 7:30–10:00 | 75–100% | A small settlement lands (gaining or losing one thing) + a question that must be answered |

5-minute version: cold open 0:00–0:20, setup 0:20–1:10, one turn 1:10–3:20, episode end 3:20–5:00. 20-minute version: cold open 0:00–1:00, setup 1:00–5:00, first turn 5:00–9:00, escalating confrontation 9:00–17:00 (two four-minute sections), episode end 17:00–20:00.

Whole season: episodes 1–3 establish the world and the main question, each episode a self-contained small case; episodes 4–9 confront and turn, changing a relationship or the leverage every 2–3 episodes; episodes 10–12 close the main question and leave a renewal hook, without opening a crowd of new factions.

Three hard constraints: ≤ 6 scenes per episode and ≤ 5 speakers per scene; a person must appear within the first 40 seconds of the cold open; the question at the episode's end must come from this episode's choice, not from a "next episode" preview.

## 5. Asset list

| Type | Quantity | Must make a board | Note |
|---|---|---|---|
| Main characters | 5–8 | Yes | Both leads + key opponents are mandatory; compare outline and brightness side by side |
| Ensemble / supporting | Per scene count | Graded | Small groups get stable markers; large groups only get the permitted appearance range |
| Scenes | 8–12 (master + sub-areas) | 4–5 core ones | Make a master for a street or a building first, and take sub-areas from it |
| Key props | 5–8 | Depending on the plot | Evidence, murder weapon, letters, work badges; carry information or flip the situation through them |
| Period / injury variants | Per episode | No | Build only for costume changes, persistent injuries or time jumps |

Vehicles and animals follow the prop rules: give them a structure board, not an "atmosphere image".

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Story and screenwriting](../../methods/storyDevelopment.md) 1, 2 or 3 (2 for an idea, 3 for a novel), 4 to 9, 11, 12; [Structure rules/script](../../methods/formatRules/script.md) | Write the season's three acts first, then the first 3 episodes; each episode gets a self-contained small settlement; for serials, build episode notes and continuity notes |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 to 6 | Filter characters by "can they be told apart in the same frame" and make a "who is who"; scenes get masters before sub-areas |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2, 3, 6 to 9; [Shot design](../../methods/shotDesign.md) 2 to 7; [Performance and movement](../../methods/actingAndMovement.md) | Split clips by scene; establish the axis for each scene first (who is on the door side, who on the window side) and do not cross it on reverse shots; rewrite ensemble blocking for every clip |
| S5 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 9; [Generation and revision](../../methods/generationAndRevision.md) | Run episode 1 in full first, confirm the pacing, then batch |
| S6 | [Sound](../../methods/sound.md) | Mix dialogue first, lay music later; make two sound versions, with and without dialogue |

Not used for this category: script and narration.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix 5–10 or 10–20 minutes first, then episode count and clip count | Specification sheet |
| S1 | Season's three acts → complete scripts for the first 3 episodes | Episode outline + first three scripts |
| S2 | Inventory characters, scene masters and key props | Asset table + scene relationship map |
| S3 | Make and test boards for the 4–5 core scenes and main characters first | Adopted assets |
| S4 | Split clips by scene, marking long takes separately | Per-scene prompts |
| S5 | Run episode 1 in full before batching | Adopted segments |
| S6 | Dialogue, sound effects, score, subtitles | Mix master |
| S7 | Accept episode by episode per section 8 | Finished video |

## 8. Acceptance checklist

- [ ] Episode 5–20 minutes; episode count 12–24 or 30–80
- [ ] Clip count matches section 3; 3–5 shots per clip
- [ ] A person appears within the first 40 seconds of the cold open, and it is a consequence, not an exposition
- [ ] Each episode has a self-contained small settlement: gaining or losing one concrete thing
- [ ] ≤ 6 scenes per episode and ≤ 5 speakers per scene, every scene has a scene goal, and there are no pure transitions
- [ ] With 5 or more people in frame, at least 3 can be told apart by outline, clothing and blocking
- [ ] The question at the episode's end comes from this episode's choice; the next episode's opening answers the previous episode's question

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| The pacing feels like a stretched vertical drama, with information too dense | Writing 10 minutes with a 90-second mindset | Leave one beat of reaction or aftermath in every scene and let characters pause |
| An 18-minute episode with 6 minutes of content | Filling time with insert shots and walking | Cut it to 8–9 minutes, or add a real confrontation |
| The episode end relies on a "next episode" preview | This episode has no settlement | Move the settlement to 90% and leave only the question in the last 10% |
| The 20-minute version collapses at minute 12 | The middle lacks a turn | Add "the method fails" at the midpoint and push the settlement to 90% |
| The scene looks less and less like the same place | No master was fixed and it is rebuilt each time | Make the scene master first and take only part of it for sub-areas |
| Every scene is a meeting with talking | Conflict relies only on dialogue | Give every scene an object or position to fight over: a bait parcel, a key, a seat |
| Episode 2 opens by recapping from the start again | Afraid new viewers will not follow | Repeat the start state once and carry the backstory with one object |
| Ensemble blocking jumps in every clip | Blocking was not written as a constant | Write the spatial map and axis once per scene and paste them verbatim for every clip in that scene |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is.

- Request: "Make a mystery drama set in an old residential compound, the kind where a retired detective investigates a case."
- Settled values: 10 minutes, 12 episodes, mystery; with a per-generation cap of 15 seconds → about 40 clips per episode, split by scene.
- One sentence: episode 1's small settlement is "he gets the pocket watch back", and the question at the end is "who knows his late wife's name?"

| Time | Section | What this episode puts there |
|---|---|---|
| 0:00–0:40 | Cold open | Early morning: retired detective Gu crouches in the stairwell, turning over parcel boxes torn open across the floor to read the labels — this is already the seventh time |
| 0:40–2:30 | Setup | He has to find whoever is opening the parcels before the owners' committee meeting on Friday, or the property management will install paid parcel lockers and the elderly in the building will lose their collection point; the property manager blocks him; his method: put a bait parcel containing an old pocket watch on the third floor |
| 2:30–4:30 | First turn | The parcel is not opened, but the next day it appears at his door with his late wife's name on the label — his method has been turned against him |
| 4:30–7:30 | Escalating confrontation | The property manager tells the committee he is getting senile; the neighbour Lin, a woman living alone, admits she opened the parcels, looking for a letter sent to the wrong address — the relationship between the two turns |
| 7:30–10:00 | Episode end | He gets the pocket watch back (gaining one thing), and there is a new line engraved on its back; who knows his late wife's name? |

Scene table (≤ 6 scenes): 1-1 night · interior, stairwell / 1-2 day · interior, property office / 1-3 night · interior, third-floor stairwell / 1-4 day · exterior, outside Gu's door / 1-5 day · interior, owners' committee room / 1-6 night · interior, Lin's home.

Spatial constant for 1-5 (pasted verbatim for every clip in this scene):

```text
Owners' committee room: the long table runs east–west in the center of the room, the door is on the right wall of the frame, and two windows are on the left wall. Gu always sits on the window side of the long table, the property manager sits on the door side, and the two are 1.5 meters apart across the table. The camera is always on the south side of the long table. Daylight comes in through the left window, throwing shadows toward the right of the frame.
```

The most common mistake: writing the cold open as "an ordinary day for Gu". The cold open needs the consequence of something that has already happened.
