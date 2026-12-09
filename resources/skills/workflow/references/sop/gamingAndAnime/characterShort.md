# Character short

Answers only one question: **who is he.** It does not sell a version or teach gameplay; it makes people remember him through one choice that "only he would make".

## 1. Applicable / not applicable

- Applicable: character PV, character demo, character trailer, character short; mainly 60–90 seconds, long version 3–5 minutes.
- Not applicable: selling the game or a version → `gamePromo.md`; the playing process → `gameplayEdit.md`; re-cutting an existing work → `fanEdit.md`; multi-character long stories with per-episode advancement → `shortDrama/aiComicDrama.md`.
- **One-sentence criterion: does the whole film answer only "who is he"?** Once it has to answer "how do you play this game", it does not belong to this category. With only settings and no scene, add a scene first.

## 2. Must-ask before starting

One at a time; skip what is already known. If question 1 is unclear, the rest are pointless.

1. What does this character want most, and what is he most afraid of losing? — One film answers only this question.
2. Do viewers know him now: a brand-new character, one with existing fans, or an internal figure? — Determines whether to spend 5 seconds establishing identity.
3. Is there established setting that cannot be changed: appearance, age, relationships, ability limits?
4. Are there existing key art, models and voice lines? — Determines whether to make a sheet or reference directly.

If they say "either is fine" twice, settle conservative values: 75 seconds, no dialogue, and state that this can be overturned; if you cannot get what the character wants and is afraid of losing, give two concrete versions for them to choose.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Duration | 60–90 seconds; long version 3–5 minutes | |
| Number of pieces | Duration ÷ the selected model's single-request limit, rounded up | Emotional shots get their own piece |
| Single shot | 2–4 seconds; emotional shots may be 5–6 seconds | Long shots for expressions, short shots for actions |
| Dialogue | Single line ≤ 20 characters; whole film ≤ 6 lines | Talk about the character, do not explain the setting |

## 4. Structure

Five parts for one character: **want → blocked → pressure → choice → afterglow**. 60-second baseline:

| Segment | Duration | Proportion | What this segment must accomplish |
|---|---|---|---|
| Appearance | 0–5 seconds | 0–8.3% | What he is doing; one action defines the personality, no résumé, no caption card |
| Gap | 5–18 seconds | 8.3–30% | What he wants, what he lacks; reveal it through one small thing, not narration |
| Pressure | 18–38 seconds | 30–63.3% | Two small things push him into a corner; the second cost is more expensive than the first |
| Choice | 38–50 seconds | 63.3–83.3% | He makes a choice "only he would make"; no explanation |
| Afterglow | 50–60 seconds | 83.3–100% | One action, one line, one empty shot; no summary, no moralizing |

The long version splits "pressure" into two rounds, with the five parts and proportions unchanged. The character demo follows another set: appearance 0–10% → combat showcase 10–60% → one contrast (he is strong, but also gets tired and afraid) 60–85% → end on the signature move 85–100%; skills grow out of the plot, do not repeat skills.

Three hard constraints: one film answers only one question; do not add abilities, secrets or plot clues, only visible details; the ending does not summarize or moralize.

## 5. Asset list

| Type | Quantity | Must make a sheet | Description |
|---|---|---|---|
| Protagonist | 1 | Yes | Four-view sheet + two close-ups: expressionless / smiling |
| Opponent / regular co-stars | ≤ 2 | Yes | Check side by side whether they can be told apart; do "who is who" first |
| Variants | Per plot | Change from the previous state | Outfit changes, injuries, age; do not overwrite old files |
| Scene masters | 2–3 | Yes | One per location |
| Identifying object | 1–2 | Depending on shots | Weapon, accessory, pattern; the audience recognizes the character by it |
| Voice | 1 | No | One voice block, reused across films |
| Title card and end card | 1 set | No | Composited in post |

All pictures can be completed by generation; the protagonist sheet must pass testing first.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and drama](../../methods/storyDevelopment.md) 4, 5, 9 | Write one "character function" sentence ("responsible for leading the way, but unwilling to hand over the key") + a five-part beat table + 3 lines; do not write a biographical timeline |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 3 to 7 | The protagonist sheet must pass the ten tests and the four pressures of crying, laughing, speaking and making a phone call; variants change from the previous state |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2 to 10; [Performance and movement](../../methods/actingAndMovement.md) 1 to 7, 10; [Shot design](../../methods/shotDesign.md) 2, 6, 7; [Sound](../../methods/sound.md) 4 | Write one performance master file, rewritten for the current scene each time; write expressions as actions and time slices ("look at the hand first, then raise the eyes"), not adjectives; reveal the skill once in combat and once at the end |
| S5 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 9; [Generation and revision](../../methods/generationAndRevision.md) | Run the "face" first, then the "action"; lock hairstyle, identifying object and clothing across pieces |
| S6 | [Sound](../../methods/sound.md) 9 | Fix the voice first; voice acting before lip sync |

This category does not use: script and voice-over.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the use, duration and setting boundaries | Specification table |
| S1 | Character function + beat table + lines | Beat table |
| S2 | Inventory only what will be in frame: protagonist, co-stars, scenes, identifying objects, voice | Asset table |
| S3 | Make and test the protagonist sheet first; variants | Adopted assets |
| S4 | Write prompts per piece; emotional shots get their own piece | Per-piece prompts |
| S5 | Run the face first, then the action | Adopted segments |
| S6 | Voice, voice acting, subtitles | Mixdown version |
| S7 | Section 8 checklist; finished films in each aspect ratio | Finished film |

## 8. Acceptance checklist

- [ ] Duration and piece count match section 3
- [ ] In the first 5 seconds viewers know "who he is and what he is doing", with no résumé subtitles
- [ ] The whole film answers only one question; no new abilities, secrets or new characters
- [ ] The protagonist is recognizable under different actions, shot sizes and locations (test records exist)
- [ ] The face is not smoothed, slimmed or aged; two people in the same scene can be told apart at a glance
- [ ] The choice is made by him, not by coincidence, a phone call or an outside force
- [ ] The ending does not moralize; the last shot can stand on its own
- [ ] Dialogue ≤ 6 lines, single line ≤ 20 characters

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| After watching, you do not know who he is | Using narration to recite the setting | Delete the narration; add one small thing "only he would do" |
| The character is like cardboard | Only strong, no cost | Add one contrast: he also gets tired, afraid and miscalculates |
| Skill showcase feels disconnected | The demo segment is a standalone block | Grow the skill into the plot |
| Empty expressions, like posing | Wrote adjectives | Rewrite as actions and time slices |
| The character sheet does not match the in-game model | Redrew the asset from imagination | For characters with an existing model, make the character sheet from model screenshots |
| Another summarizing line added in the afterglow | Afraid the audience did not understand | Delete it; keep one action or one empty shot |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality; the character is illustrative.

- Requirement: "Make a 60-second character short for A Yuan, the lamp keeper in our game."
- Settled values: original character, existing key art and voice; shown to players; no dialogue, only one line in the afterglow.
- Character function: "Responsible for keeping the lamps, but unwilling to light the last one."

| Time | Segment | What goes in |
|---|---|---|
| 0–5 seconds | Appearance | He wipes the lampshade with his sleeve, then wipes it again |
| 5–18 seconds | Gap | The last lamp at the top of the tower is covered in dust; he walks around it every time |
| 18–38 seconds | Pressure | A storm comes; the lamps below go out one by one; he fixes one, and another goes out |
| 38–50 seconds | Choice | He walks to the last lamp, lights it, and an old photo of a person is reflected on the lampshade |
| 50–60 seconds | Afterglow | He sits under the lamp and says the only line in the whole film: "Come back." |

Performance master file (excerpt):

```text
阿沅，三十出头，瘦，肩背微驼——在塔顶的风里站了十年。他一直在等一艘不会回来的船。
习惯：紧张时用拇指反复擦衣角；有人提到海，他先看窗外再回答。
步态：踩着木楼梯数步子走，重心压在脚跟。
但当灯灭时，他会跑——那是全片唯一一次他动得快。
```

(A Yuan, early thirties, thin, shoulders slightly hunched — has stood in the wind at the top of the tower for ten years. He has been waiting for a ship that will not come back. Habit: when nervous, he rubs the corner of his clothes with his thumb repeatedly; when someone mentions the sea, he looks out the window before answering. Gait: walks on the wooden stairs counting his steps, weight on the heels. But when a lamp goes out, he runs — that is the only time in the whole film he moves fast.)

The most easily made mistake: use narration at the start to say "he is the last lamp keeper". Delete it; let him wipe the lampshade twice, and the personality comes out.
