# Motion comic

A comic video made with **still frames + deterministic layer motion**: panel-to-panel progression, push-pull and pans, local motion effects (blinking, strands of hair, lip movement), voice acting and subtitles. The cost is in "drawing" and "layout", not "generation".

## 1. Applicable / not applicable

- Applicable: existing comics, webtoons and IP illustrations to be turned into video; or when the budget cycle is insufficient for continuous generation. A serial vertical series with 60–90 seconds per episode.
- Not applicable: needing continuous performance, large movements and long fight shots → `aiComicDrama.md`; real live action → do not follow this document; single brand, product or city films → `promotionalVideos/`.
- **One-sentence criterion: is there a continuous process in the picture that "moves from A to B"?** Only scaling, displacement and layer parallax → follow this document; a character completes a full continuous action → go to `aiComicDrama.md`.

## 2. Must-ask before starting

One at a time.

1. Where do the picture materials come from: existing comics or illustrations on hand, or do they need to be drawn new? — Determines the workload and the consistency baseline.
2. How long is a single episode, and how many episodes? — Determines the panel density and the production capacity.
3. To what level should the motion go: micro motion (breathing, strands of hair), medium motion (push-pull + local), or close to animation? — Determines cost and failure rate.
4. How should the voice be produced: TTS, a real person, or first silent to check the rhythm? — Determines lip movement and pauses.

If they cannot answer, settle conservative values: draw new, 60 seconds, medium motion, TTS, and state that this can be overturned.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Per-episode duration | 60–90 seconds | 60 seconds is the lower limit |
| Panels | 3–5 seconds per panel; 12–20 panels for 60 seconds, 18–30 panels for 90 seconds | Panel count = per-episode duration ÷ panel length; any panel over 6 seconds must be held up by camera movement or dialogue |
| Lines | ≤ 12 per episode, one line per panel | |

## 4. Structure

60-second episode:

| Segment | Duration | Proportion | What this segment must accomplish |
|---|---|---|---|
| Still-frame hook | 0–2 seconds | 0–3.3% | A picture with the most information: the character at the scene of the conflict, not scenery |
| Three-panel progression | 2–10 seconds | 3.3–16.7% | Three panels, three lines, each panel changes the information (who, wants what, blocked by what) |
| Dialogue and motion effects | 10–40 seconds | 16.7–66.7% | One picture change every 3–5 seconds (panel change, push-pull, local motion), lines advance the conflict |
| Reversal freeze | 40–52 seconds | 66.7–86.7% | One large panel that flips the earlier understanding |
| Episode end | 52–60 seconds | 86.7–100% | One line or one action leaving a question that must be answered |

The 90-second version uses the same proportions: 0–3 / 3–15 / 15–60 / 60–78 / 78–90 seconds.

Series level: within 10 seconds of episode 1, make clear "what rules, what relationships"; a small settlement every 5 episodes; the last episode answers the main question.

Three hard constraints: one picture change every 3–5 seconds; ≤ 12 lines per episode, one line per panel; the episode ends on an unfinished sentence or an action.

## 5. Asset list

| Type | Quantity | Must make a sheet | Description |
|---|---|---|---|
| Protagonist design | 1 set | Yes | Three-view sheet + 6–9 expressions (happy, angry, sad, surprised, awkward, cold, smiling, crying) |
| Supporting character design | 2–3 | Yes | Distinguished by hair color, silhouette and clothing color blocks |
| Scenes | 3–5 | Yes (layered) | Each split into foreground, midground and background layers for parallax and push-pull; fix one 3/4 viewpoint |
| Props | 2–4 | Depending on the plot | Evidence, tokens, phone interfaces; must be able to move independently |
| Motion effect material | Per panel | No | Blinking, lip movement, strands of hair, rain and snow, light spots, 2–3 frame loops each |

**Layering is a hard requirement**: without splitting layers, you can only push-pull the whole image, cannot create parallax, and viewers will feel it is a PPT. Generation is used only for asset images and a few local motion effect shots (rain, smoke, light); picture motion relies on compositing parameters, not video generation.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and drama](../../methods/storyDevelopment.md) 5, 6, 8, 10; [Structure rules/script](../../methods/formatRules/script.md) 5 | Write a "panel script", not a storyboard: each panel has one line and one picture task; single line ≤ 38 characters |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 to 7; [Structure rules/assets](../../methods/formatRules/assets.md) | Add enough expressions before starting; keep the same composition and light direction when exporting layers; variants change from the previous state |
| S4 | [Shot design](../../methods/shotDesign.md) 2, 3; [Light and color](../../methods/lightingAndColor.md) 6 (the control target for 2D) | Write motion effect parameters per panel (start and end scale, displacement, duration, easing, whether it loops); write video prompts only for local motion effect shots, one shot each |
| S5 | [Generation and revision](../../methods/generationAndRevision.md) | Use only for local motion effect shots |
| S6 | [Sound](../../methods/sound.md) 9 | Fix the voice first, then lay out the panels and match lip movement |

This category does not use: segmentation and assembly (no continuous generation), the motion mechanisms of performance and movement.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix the motion level and the per-episode panel count | Specification table + panel count table |
| S1 | Panel script | Panel table (panel number, duration, line, motion effect) |
| S2 | Inventory existing material first; reuse instead of drawing new; add expressions first if insufficient | Asset table + gap list |
| S3 | Protagonist three-view sheet, expressions, 3–5 layered scenes | Adopted assets |
| S4 | Motion effect parameters per panel; write prompts for the few local motion effect shots | Motion effect parameter table |
| S5 | Composite according to the parameters; generate and overlay local motion effect shots | Composited film |
| S6 | Voice, lip sync, subtitles, sound effects | Mixdown version |
| S7 | Accept per section 8 | Finished film |

## 8. Acceptance checklist

- [ ] Per-episode 60–90 seconds; 12–20 panels for 60 seconds, 18–30 panels for 90 seconds
- [ ] Each panel 3–5 seconds, none over 6 seconds; one picture change every 3–5 seconds
- [ ] ≤ 12 lines per episode, one line per panel; single line ≤ 38 characters
- [ ] Foreground, midground and background layers correct, no misalignment or edge cut when pushing and pulling
- [ ] Characters consistent across panels: hair color, eye color, clothing, scar and mole positions
- [ ] Dialogue takes priority; the score sits under the dialogue; lip movement and pauses match the voice
- [ ] Subtitles do not cover faces or press on the bottom and right edges

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Like a PPT, one image holds for 10 seconds | Too few panels, no motion effects | Fill to the specified panel count, give each panel push-pull or local motion |
| Motion effects too large, like a slide transition | Excessive displacement or scaling | Single-panel displacement ≤ 8% of the picture, scaling within 1.0→1.15, use easing not linear |
| Layer edges cut or misaligned | Layers not aligned when splitting | Export the three layers with the same composition, leaving 5% margin on each edge |
| Voice is faster than the picture | Picture first, voice later | Fix the voice duration first, then lay out panels |
| Not enough expressions, everything carried by lines | Expressions not made in sufficient number | Add 6–9 expressions first, then divide into panels |
| Background perspective does not match the characters | The scene is not from the same viewpoint | Fix the scene at one 3/4 viewpoint and place the characters according to that viewpoint |
| The second half of the 90-second version drags | Panel count copied from the 60-second version | Re-layout with 18–30 panels, giving the extra panels to the reversal and episode end |
| Rain and snow effects cover faces | The particle layer is above the character layer | Put particles behind the character layer, or avoid the face area |
| The same character changes size from panel to panel | The character's scale in frame was not fixed | Fix one character height proportion per shot size, used for the whole episode |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "I have a webtoon I drew myself and want to turn it into a vertical motion comic."
- Settled values: existing webtoon, 60 seconds, medium motion, TTS; for 60 seconds, 15 panels at 3–5 seconds each.
- One sentence: the question at the end of episode 1 is "why does the person behind the door recognize this cat?"

Panel table (excerpt):

| Panel | Time | Line | Picture task | Motion effect parameters |
|---|---|---|---|---|
| 01 | 0–2 seconds | — | Still-frame hook: rainy night, a delivery rider holding a soaked cat stands at a stranger's door | Scale 1.00→1.06, ease out, rain layer loops |
| 02 | 2–5 seconds | "Is this your cat?" | The door opens a crack | Door panel shifts 3% horizontally, ease in and out |
| 03 | 5–8 seconds | "Its name is Doudou." | Half a face appears in the door gap | Character layer moves up 2%, blink 2 frames |
| 04 | 8–10 seconds | "But it went missing three years ago." | Close-up of the cat's eyes | Scale 1.10→1.15, pupil layer dilates slightly |
| …… | | | | |
| 11 | 40–52 seconds | "The person who took it away that day was you." | Reversal freeze: one large panel, a photo of the delivery rider from three years ago on the wall | Parallax: foreground door frame 4%, background wall 1% |
| 15 | 57–60 seconds | "You…" | Episode end: the delivery rider steps back half a step, the umbrella falls to the ground | Umbrella layer drops 6%, stops, does not loop |

The most easily made mistake: stuffing two lines into the reversal panel. One line per panel; move the second line to the next panel.
