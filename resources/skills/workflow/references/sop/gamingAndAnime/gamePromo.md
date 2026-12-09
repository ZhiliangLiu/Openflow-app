# Game promo

Do one thing only: **make people want to play**. Whether the material is real gameplay or CG decides credibility, and a single selling point is enough to leave a memory.

## 1. When it applies / when it does not

- Applies: concept trailers, gameplay trailers, launch trailers, update trailers, in-engine demos; the goal is to make people pre-register, add to a wishlist, download or come back; 15–180 seconds.
- Does not apply: the process of playing and highlights → `gameplayEdit.md`; only one character → `characterShort.md`; re-cutting existing footage → `fanEdit.md`; selling, lead capture, ad feeds → `ecommerceAds/`.
- **One-sentence test: after watching, do they know "how this game plays" and "what to do next"?** If there is only atmosphere and no action, add the core gameplay and a call to action first. If the game has not a single segment that can be recorded, produce a concept piece first and mark it "not real gameplay".

## 2. Must-ask questions before starting

One at a time, skip what you already know.

1. Which kind of trailer: concept, gameplay demo, launch, update, or a 30-second short? — Decides ratios, duration and pacing.
2. What should they do after watching: pre-register, add to wishlist, download, update, or just remember? — Decides the last 5 seconds.
3. Is the material real gameplay, CG, or both? — Decides the division of shots.
4. What is the single core gameplay or selling point to highlight? — One film sells one.

If two answers in a row are "either is fine", fall back to conservative values: a 60-second horizontal launch trailer, and state that these can be overruled; if the selling point cannot be drawn out, give two directions to choose from.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Duration | Concept 60–120 s; gameplay 60–180 s; launch 60 s; update 45 s; short 30 s; short-film style 20–45 s | Choose the tier by trailer purpose |
| Versions | One master each in horizontal and vertical | Re-compose the vertical version; key information inside the middle 60% |
| Per shot | Main shots 1–3 s, highlight shots 0.5–1 s | Movement from frame 1, and one understandable line within 2 seconds |

## 4. Structure

60-second launch trailer:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| Hook | 0–3 s | 0–5% | The most intense frame in the film with a 3–7 character line; no explanation, no logo |
| World and identity | 3–9 s | 5–15% | Where this is, who you are, what you have to do, in one sentence |
| Core loop | 9–27 s | 15–45% | What the player actually does: fight, run, solve, build, draw; one action per section |
| Escalation | 27–45 s | 45–75% | Bigger enemies, deeper maps, higher stakes; make "there is more" visible |
| Peak | 45–54 s | 75–90% | The most expensive shot in the film; music lands on its heaviest beat |
| Close | 54–60 s | 90–100% | Title card + date + one action instruction |

30-second placement version: hook 0–3, core loop 3–9, peak 9–24 (the most expensive shot hits twice in a row), close 24–30 s.

Variants: for concept and gameplay trailers, lengthen the core loop and compress the escalation, and say plainly "not real gameplay" if there is none; for an update trailer, write from the veteran player's view — "what is new, when, and why come back"; for short-film style, keep only hook, core loop and close.

Three hard constraints: one film sells one selling point; let viewers tell real gameplay from CG; give "what to do next" in the last 5 seconds.

## 5. Asset list

| Type | Quantity | Must make a board | Note |
|---|---|---|---|
| Protagonist / key characters | 1–3 | When filling in CG | Same design as the in-game model; do not create a second version |
| Main scenes | 2–4 | When filling in CG (master) | One location per section |
| Signature weapon / prop | 1–2 | Depending on the shot | Make it only when a close-up must show its structure |
| Logo and title card | 1 set | No | Vector source files; composited in post, never drawn by the model |
| Music, sound effects, fonts | 1 track + 6–10 + 1–2 | No | Clear beats and hit points |

When real gameplay dominates, make no new boards; generation only fills CG sections and atmosphere shots that gameplay cannot capture.

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 2, 3 | No story; write a selling-point list: keep one main selling point and demote the rest to support; a 60-second beat sheet |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 3 to 7 | When filling in CG, align character boards with the in-game model; the board's identity takes priority over style |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2, 3, 6, 7; [Shot design](../../methods/shotDesign.md) 2, 7; [Performance and movement](../../methods/actingAndMovement.md) 10, 11 | Calculate clip count from the chosen model's per-generation cap; give highlight shots their own clip so they can be rerun; write the five stages of contact and the sense of impact for fights |
| S5 | [Generation and revision](../../methods/generationAndRevision.md) 1 | Splice a silent rough cut first to confirm pacing, then generate; run CG and gameplay separately |
| S6 | [Sound](../../methods/sound.md) 6, 9 | Fix the music first and cut to the beat; sound effects only fill what the picture lacks |

Not used for this category: story and screenwriting (unless it is a narrative concept piece).

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix duration and clip count; establish real gameplay or CG | Specification sheet |
| S1 | Selling-point list + beat sheet | Selling-point table + beat sheet |
| S2 | Inventory only what appears: screen recordings, characters, scenes, logo, fonts | Asset table |
| S3 | Make character and scene boards when filling in CG | Adopted assets |
| S4 | Prompts for CG sections | Prompt list |
| S5 | Silent rough cut → generation → splicing | Adopted segments |
| S6 | Music, sound effects, title card | Mixed version |
| S7 | Accept horizontal, vertical and each duration separately | Finished versions |

## 8. Acceptance checklist

- [ ] Duration matches section 3
- [ ] Movement within the first 2 seconds, with one understandable line; no logo opening, no black screen
- [ ] The film sells one selling point and the viewer can repeat it in one sentence
- [ ] Real-gameplay sections and non-gameplay sections are distinguishable
- [ ] The last 5 seconds give a clear action
- [ ] The vertical version does not cut off the crosshair, health bar or subtitles

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| After watching, you do not know how to play | Only atmosphere | Add a 12–18 second section of "what you actually do" |
| CG is taken for real gameplay | No distinction made | Add a "not real gameplay" corner tag, or bring the gameplay section earlier |
| The vertical version cuts the health bar | Centre crop | Re-compose for vertical |
| The music is loud but has no punch | Cut points are not on the beat | Fix the track and beat points first, then place shots |
| The ending stops on atmosphere | No call to action | Fix three things in the close: title card, date, action instruction |
| UI covers the subject in the gameplay recording | Debug and extra UI were left on | Record a clean dedicated version, or mask them in post |
| The launch date is wrong | Used old material | Get written confirmation of the final date from the publisher |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is; the game is illustrative.

- Request: "Our indie game Lampkeeper is launching and we want a 60-second trailer."
- Settled values: mainly real gameplay, with a CG storm at the start; after watching, add to wishlist; only one selling point: "repair lamps at night, collect driftwood by day, and if the lamp goes out the boats never come back".

| Time | Section | What plays |
|---|---|---|
| 0–3 s | Hook | A huge wave slams the lighthouse; the lamp flickers but does not go out; subtitle "the lamp must not go out" |
| 3–9 s | World and identity | You are the last lampkeeper on a solitary island |
| 9–27 s | Core loop | Gameplay: climb the tower to repair the lamp at night, pick up parts on the beach by day |
| 27–45 s | Escalation | Bigger storms, fewer parts, the first ship appears in the distance |
| 45–54 s | Peak | Gameplay: the lamp comes back on, the beam sweeps the sea, the ship turns and comes to shore |
| 54–60 s | Close | Title card + launch date + "add to wishlist" |

The wave in the first 0–3 seconds is CG, with "not real gameplay" tagged in the corner; from 9 seconds on everything is gameplay, tagged "real gameplay".

The most common mistake: the opening CG looks so good it is taken for gameplay. Tag it clearly and release the gameplay section as early as possible.
