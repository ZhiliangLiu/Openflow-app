# Vertical short drama

A vertical serial with 60–90 seconds per episode and dozens of episodes in a row, relying on hooks in every episode to make people want the next. There is only one criterion: every episode ends with a question that a character has brought upon themselves and must answer.

## 1. Applicable / not applicable

- Applicable: live-action or AI-simulated live-action short dramas that are vertical, 60–90 seconds per episode, and serialized (40–80 episodes); you have a novel, script, or a "satisfying setup" in hand and need to split it into an episode-by-episode serial.
- Not applicable: horizontal serials over 5 minutes per episode → `landscapeDrama.md`; non-realistic styles such as anime, Chinese animation, or Japanese anime → `aiComicDrama.md` (look at the style, not whether it is AI-generated); still frames plus displacement → `motionComic.md`; only one piece whose purpose is awareness or sales → `promotionalVideos/`, `ecommerceAds/`.
- **One-sentence criterion: can two adjacent episodes be swapped?** If they can, you are writing a unit drama; go to `episodicSitcom.md`; if not, make a continuous hook per this file.

## 2. Questions to ask before starting

One at a time; answer one before asking the next; skip what is already known.

1. How long is one episode, and how many episodes in total? — decides clip count and production volume.
2. What is the protagonist's current situation, and what are they most afraid of losing? — decides whether the opening hook holds.
3. What is the opponent using to pressure them, and should the end of episode one feel satisfying or suspended? — decides the first episode's conflict direction.
4. How is the voice produced: native model audio, or external TTS or a real person? — decides how to write lip-sync shots.

If after two asks it is still "whatever", apply conservative values: 90 seconds, 60 episodes, native audio, and state that it can be overridden; if the protagonist's situation and conflict direction cannot be elicited, give two concrete versions to choose from.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Episode duration | 60–90 seconds | 90 seconds is the common tier |
| Episode count | 40–80 episodes | The first 3 episodes decide retention; make the first 3 before committing to the full run |
| Scenes per episode | ≤ 3 scenes, ≤ 3 characters | Viewers should not have to remember a fourth person |
| Clip count | Episode duration ÷ selected model's per-generation limit, rounded up | Algorithm in methodology [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2; set clip count before writing the script |

## 4. Structure

90-second episode:

| Segment | Duration | Percentage | What this segment must accomplish |
|---|---|---|---|
| Opening | 0–3 s | 0–3.3% | One line or one action pushes the character into conflict; no background exposition, no title card |
| Triple hook | 3–12 s | 3.3–13.3% | Three layers of information: identity flips once, motive flips once, relationship flips once |
| Escalation | 12–45 s | 13.3–50% | The opponent raises the stakes; the protagonist uses the wrong approach the first time and pays a visible cost |
| Peak | 45–75 s | 50–83.3% | Pushed to the edge, makes a choice that will change the situation |
| Cut-off | 75–90 s | 83.3–100% | Cut at the impact point, not the afterglow; leave a question that must be answered |

The 60-second version uses the same percentages: 0–2 / 2–8 / 8–30 / 30–50 / 50–60 seconds, with the same segment tasks.

Series layer: the first 30 seconds of episode 1 establish the situation, rules, and cost; a mid-settlement every 5–10 episodes (win a round or lose something); the final episode answers the main question and opens no new mystery. Rotate episode-end hook types: identity reversal, dead end, hidden identity, countdown, exposure.

Three hard constraints: ≤ 3 characters per episode; at least one information change every 15 seconds (identity, motive, relationship, leverage); the end-of-episode question is brought about by the character, not by a phone call, coma, or coincidence.

## 5. Asset list

| Type | Quantity | Make a sheet? | Notes |
|---|---|---|---|
| Protagonist | 1 | Yes | Four views + blank-expression close-up + smiling close-up |
| Opponent | 1 | Yes | Check side by side with the protagonist that silhouette, volume, and value can be separated |
| Recurring supporting characters | ≤ 2 | No; reuse old images | Those appearing only in dialogue do not get one |
| Main scenes | 3–5 | Yes (masters) | Home, company or shop, street, hospital or restaurant; record states for different times, do not rebuild |
| Key props | 2–3 | Depends on story | Evidence, tokens, phone; make only when they convey information or trigger events |
| Costume and injury variants | Per episode | No | Modify from the previous state, name new states independently |

All images are generated; when factual images (certificates, notices, test readings) appear, make them in a realistic style and do not fabricate information that could be taken as true.

## 6. Methodology references

Files below are in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and dramaturgy](../../methods/storyDevelopment.md) 1, 2 or 3 (read 2 for an idea, 3 for a novel), 4, 5, 6, 8, 11, 12; [Format rules/script](../../methods/formatRules/script.md) | Split episodes by change units and paid beats; one episode resolves one thing; rotate the end-of-episode question and six hook types per section 6; ≤ 3 scenes per episode |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1–6 | Enforce the three conditions for an asset; characters newly appearing in one episode do not enter assets; the three sheets for protagonist, opponent, and main scene pass ten tests first |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2, 4, 7, 8; [Shot design](../../methods/shotDesign.md) 2, 6; [Performance and action](../../methods/actingAndMovement.md); [Sound](../../methods/sound.md) 5 | One clip holds 3–5 shots, each 4–8 seconds; one line per shot to make lip-sync changes easy; default medium close-ups and close-ups, subject within the middle 60% of the frame width |
| S5 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 9; [Generation and rework](../../methods/generationAndRevision.md) | Run the full episode 1 process before batching; the end-of-episode shot is a separate clip, easy to rerun |
| S6 | [Sound](../../methods/sound.md) 9; [Script and narration](../../methods/scriptsAndNarration.md) 6 | Voice before lip sync; impact points get sound effects; subtitles avoid the bottom and right edges of the frame |

This category does not use: the evidence chain and version matrix of script and narration.

## 7. Production workflow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Set episode duration and count; calculate clip count per section 3 | One-page spec sheet |
| S1 | Write the episode breakdown first, then the first 3 episode scripts; do not split by chapter number | Episode breakdown + first 3 scripts |
| S2 | List only what will be reused; characters appearing only in one episode do not enter the library; those appearing in more than two segments get one episode reference image | Asset table (with states and provenance) |
| S3 | Make the three sheets for protagonist, opponent, and main scene first; start only after tests pass | Adopted assets |
| S4 | Split an episode by clip count; the end-of-episode shot is a separate clip | Prompts for each episode |
| S5 | Run the full episode 1 process before batching; rewrite light direction, clothing, and injuries across clips per methodology | Adopted segments |
| S6 | Voice, sound effects, subtitles | Mixed version |
| S7 | Accept episode by episode per section 8 | Final cut |

## 8. Acceptance checklist

- [ ] Each episode 60–90 seconds; clip count matches the section 3 algorithm
- [ ] The first 3 seconds have conflict or one strong line; no scenery, no title card
- [ ] At least one information change every 15 seconds
- [ ] ≤ 3 scenes and ≤ 3 characters per episode
- [ ] The episode cuts at the impact point; the question is brought about by the character
- [ ] A single line ≤ 38 Chinese characters, with room to breathe for voice
- [ ] 3–5 shots per clip, 4–8 seconds per shot, cuts written as absolute seconds
- [ ] Subtitles do not cover faces or press against the bottom and right edges
- [ ] Cross-episode continuity: clothing, injuries, prop states, and light direction checked in at least three items

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| First 3 seconds are city empty shots | Promo-film thinking | Switch to an action the character is doing; the first line is the conflict |
| 90 seconds stuffed with 3 minutes of information | Wrote one episode as a complete scene | Cut to one thing: one goal, one obstacle, one twist |
| Twist relies on coincidence or a phone call | Did not plant leverage earlier | Add the opponent's leverage and the protagonist's approach (Story and dramaturgy 3) |
| Every episode's hook looks the same | Only one hook type | Rotate five hook types |
| Vertical frame full of extreme long shots | Reusing horizontal shot sizes | Switch to medium close-ups, use foreground-background relationships instead of horizontal information |
| Episode ends on a "satisfying close" | Cut too late | Cut at the impact point; rather lose 5 seconds |
| More than 3 characters and viewers cannot remember | Ensemble not tiered | Merge characters with the same function, or demote one to "mentioned only" |
| The opening line cannot finish in 3 seconds | Dialogue too long | Keep the opening line under 12 Chinese characters; action before dialogue |
| Massive drop-off around episode 8 | Constant pressure with no settlement | Every 5–10 episodes let the protagonist win a round or lose something |
| Protagonist is bullied throughout with no counterattack | Only wrote suppression, no approach | Give the protagonist one approach under limited resources each episode, even if it fails this time |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to reality.

- Requirement: "想做个复仇爽剧，女主被赶出家门，后来回来打脸。" ("Want to make a revenge power-fantasy drama: the heroine is kicked out of the family home and later comes back to slap them in the face.")
- Values: 90 seconds, 60 episodes; selected model's per-generation limit counted as 15 seconds → 6 clips per episode, with the end-of-episode shot as a separate clip.
- One sentence: the end-of-episode question in episode 1 is "遗嘱上那个签名是谁签的？" ("Who signed that signature on the will?")

| Time | Segment | Image and sound |
|---|---|---|
| 0–3 s | Opening | 灵堂门口，继母把女主的行李箱踢出门槛："这个家没你的位置。" (At the funeral hall entrance, the stepmother kicks the heroine's suitcase over the threshold: "There is no place for you in this family.") |
| 3–12 s | Triple hook | 身份翻：她亮出律所工牌，她是这桩遗产案的代理律师；动机翻：她不是来闹，是来查父亲的死因；关系翻：继母身边站着的是她前未婚夫 (identity flip: she shows her law firm badge — she is the lawyer on this inheritance case; motive flip: she is not here to make a scene but to investigate her father's death; relationship flip: standing beside the stepmother is her ex-fiancé) |
| 12–45 s | Escalation | 继母当众宣读遗嘱，全部财产归继子；她当场质疑笔迹（第一次用错办法），被众人推出灵堂，手腕被门框划破 (the stepmother reads the will aloud, leaving all property to the stepson; she questions the handwriting on the spot (first wrong approach), is pushed out of the hall, and cuts her wrist on the door frame) |
| 45–75 s | Peak | 她回到灵堂，在父亲遗像前拿出一支旧录音笔——公开，还是私下拿去要挟继母？她按下播放键 (she returns to the hall, takes an old voice recorder from in front of her father's portrait — make it public, or use it privately to blackmail the stepmother? She presses play) |
| 75–90 s | Cut-off | 录音里父亲说"遗嘱我还没签"，切在继母脸色变的那一下 (on the recording her father says "I haven't signed the will yet"; cut on the moment the stepmother's expression changes) |

The opening of the first prompt (Seedance, excerpt):

```text
【场景背景】傍晚灵堂门口，继母把女主的行李箱踢出门槛。这一条要交付：她被赶出门，却亮出律所工牌。
【拍摄模式】3 镜。0.0 秒开始，4.0 秒、9.5 秒处硬切，总长 15 秒。
【开场状态】镜头 1：女主站在门槛外，画面右三分之一，左手握着行李箱拉杆；继母站在门槛内，画面左三分之一，右脚已贴着箱子侧面。所有主体已就位，之后不再有人入画。
【动作时间轴】镜头 1 —（0.0–4.0 秒）机位与构图锁定。0.5 秒 继母右脚一蹬，箱子滑出门槛；0.8 秒 继母："这个家没你的位置。"；2.6 秒 箱子撞上女主小腿停住，她低头看了一眼，没有后退。4.0 秒硬切，切在她抬眼的那一帧。
```

The easiest mistake: writing the opening as a wide shot of the funeral hall or funeral setup. The first second must be the action of kicking the suitcase.
