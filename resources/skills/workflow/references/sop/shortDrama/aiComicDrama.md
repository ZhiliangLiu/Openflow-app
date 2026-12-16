# AI comic drama

A serialised comic drama that generates **continuous pictures** with a video model: the characters really move and perform, and it is the same face across shots. Its skeleton is a rule that can repeatedly force characters to make choices.

## 1. When it applies / when it does not

- Applies: non-realistic art styles such as anime, Chinese animation (guoman) and Japanese anime, generated continuously with a video model; serials of 60–120 seconds per episode and more than 60 episodes; also trailers and clips. The story contains a rule that repeatedly forces characters to make choices (world rules, identity dislocation, professional mechanisms, relationship mechanisms).
- Does not apply: realistic live-action or AI-simulated short dramas → `portraitDrama.md` (over 5 minutes per episode → `landscapeDrama.md`); real live action or face replacement → not per this file; still frames with push-ins and local animation → `motionComic.md`; single brand films and promos → `promotionalVideos/`.
- **One-sentence test: is the art style non-realistic anime, Chinese animation or Japanese anime?** If yes, use this file; for realistic live action or simulated people, go back to `portraitDrama.md`.
- Check the story with one more question: delete that rule and how much of the story is left? If it falls apart when deleted, the skeleton is holding; if the rule can be deleted, add one that repeatedly forces characters to make choices rather than changing category.

## 2. Must-ask questions before starting

One at a time.

1. Which style: Japanese anime, Chinese animation, or cel-shaded 3D (3D rendered to look 2D)? — Decides the asset route (the style itself is locked with one block of text in step two of the flow; for realistic simulated people, switch to `portraitDrama.md`).
2. How long is an episode, and how many episodes? — Decides clip count and production volume.
3. What is the core rule in the story, and what does using it once cost? — Decides whether the first episode holds up.
4. How is the voice produced: the model's native audio, or external TTS or real people? — Decides how lip-sync shots are written.

If you cannot get answers, fall back to conservative values: 90 seconds, a 12-episode trial run first, native audio (the style is fixed in step two of the flow, not here), and state that these can be overruled; if the core rule cannot be drawn out, give two different mechanisms to choose from.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Episode duration | 60–120 s | AI short-drama episodes are now basically fixed at 1–2 minutes |
| Episode count | 60–100 | Do 12–20 episodes as a first-season trial, then decide whether to go to full length |
| Clip count | Episode duration ÷ the chosen model's per-generation cap, rounded up | Clip count sets how many times drift happens across clips, not just the budget |

## 4. Structure

90-second episode:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| The rule peeks out | 0–3 s | 0–3.3% | One anomaly: the rule works for the first time, without explaining nouns |
| Situation and cost | 3–15 s | 3.3–16.7% | Why the protagonist cannot live an ordinary life; what not using the rule costs |
| Win the first small round | 15–45 s | 16.7–50% | The rule offers an opportunity in one hand and trouble in the other; the protagonist uses it to get one thing |
| The rule bites back | 45–70 s | 50–77.8% | The cost lands: winning this round means losing something else |
| The opponent strikes back | 70–90 s | 77.8–100% | The opponent counters reasonably, leaving one question that must be answered |

60-second version: 0–2 / 2–10 / 10–30 / 30–47 / 47–60 s; 120-second version: 0–4 / 4–20 / 20–60 / 60–93 / 93–120 s.

Rule curve: episodes 1–3 novelty (an opportunity) → 4–10 verification (repeatable) → 11–20 misjudgement (thought to be a benefit) → 21–40 cost (starts collecting debts) → after 40 limits (rewritten or paying the ultimate price). When the same rule comes back the second time, it must make people re-understand the first time.

Three hard constraints: at least one new change of the rule in every episode (new use, new cost, new limit), seen through the picture and not explained by subtitles; every shot 4–8 seconds with an action start and end inside the shot, not "a picture breathing"; fights and effects must have physical reactions.

## 5. Asset list

| Type | Quantity | Must make a board | Note |
|---|---|---|---|
| Protagonist | 1 | Yes | Four-view sheet + two close-ups, neutral and smiling |
| Opponent | 1 | Yes | Compare outline, palette and mass side by side with the protagonist |
| Regular supporting cast | 2–3 | Yes | Comic-drama viewers recognise people by colour blocks, so palettes must not clash |
| Scene masters | 4–6 | Yes | One per location |
| Rule props | 2–4 | Yes | Emblem, vessel, interface, credential; the rule must be seen through it |
| Clothing / injury variants | Per episode | No | Change from the previous state and name each new state separately |

All pictures are generated; one face keeps only one identity source.

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Story and screenwriting](../../methods/storyDevelopment.md) 1, 2 or 3 (2 for an idea, 3 for a novel), 4, 8, 10, 11, 12; [Structure rules/script](../../methods/formatRules/script.md) | Write the rule as one executable sentence first, then arrange the episode outlines by card 1 / card 2; write the first episode per the "four things" in 10; change only one aspect of the rule per episode |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 to 7 | Filter characters by palette distinguishability and scenes by reuse count; test the four core boards first (protagonist, opponent, main scene, rule prop) |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2 to 10; [Shot design](../../methods/shotDesign.md); [Performance and movement](../../methods/actingAndMovement.md) 10, 11; [Light and colour](../../methods/lightingAndColor.md) 4; [Sound](../../methods/sound.md) 5 | Fit 3–5 shots in a clip; write dialogue shots, fight shots and insert shots separately; write the five stages of contact and the sense of impact for fights |
| S5 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 9; [Generation and revision](../../methods/generationAndRevision.md) | Run episode 1 in full first; on failure, change the words first |
| S6 | [Sound](../../methods/sound.md) 9 | With external dubbing, voice comes before lips; give sound effects to rule trigger points |

Not used for this category: script and narration.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Fix episode duration, episode count and clip count | Specification sheet |
| S1 | Rule card → 12-episode outline → first-episode script | Rule card + outline + first-episode script |
| S2 | Inventory characters, scenes and rule props | Asset table |
| S3 | Make and test the four core boards first | Adopted assets |
| S4 | Storyboard the whole episode first (per-shot seconds, 4–8 s per shot), check total length, then group into clips and write per-clip prompts; dialogue shots get their own clips and are not cut evenly after a fixed clip count; after grouping, go back to the asset table and resolve the "to decide after clip grouping" items of this episode's characters by the actual clip count | Full-episode storyboard + per-episode prompts |
| S5 | Run episode 1 in full before batching | Adopted segments |
| S6 | Dubbing, sound effects, subtitles | Mixed version |
| S7 | Accept per section 8 | Finished video + asset list, episode list, prompts and segments |

## 8. Acceptance checklist

- [ ] Episode 60–120 seconds; clip count matches section 3; 3–5 shots per clip, 4–8 seconds per shot
- [ ] The protagonist is recognisable as the same person across different actions, shot sizes and locations (test records kept)
- [ ] At least one new change of the rule per episode, seen through the picture
- [ ] Fights and effects have physical reactions, not covered by slow motion
- [ ] Lip sync matches in dialogue shots
- [ ] Cross-episode continuity: at least three of clothing, injuries, prop states and rule costs match

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| A picture breathing slightly passed off as a comic drama | Using the motion-comic approach for a comic drama | The shot needs an action start, an end and a result, or move to `motionComic.md` |
| The setup relies on subtitles | The rule was not made into a visible event | Let the rule stop people entering, stop them hiding, put them on the wrong side or take resources away |
| The same payoff repeats every episode | The rule does not escalate | Change stage along the rule curve |
| 12 shots crammed into 30 seconds | Prompts written with an editing mindset | Cut to 3–5 shots and write cut points as absolute seconds |
| Sound and picture out of sync | Picture first, dubbing after | Fix the dubbing duration first, then write the action timeline to the speech rhythm |
| Expectations of a hit are too high | Supply is large, hit rate is low | Run 12–20 episodes first and use data to decide whether to go to full length |
| The rule's cost is stated but not performed | The cost has no picture | Land the cost on a visible behaviour: she cannot name a familiar person, she mistakes someone for another |
| The same character's hair colour changes between episodes | The variant was rebuilt from the master | Change from the adopted state of the previous episode |
| The fight looks like slow motion | Contact and reaction were not written | Write the five stages of contact and the sense of impact, in real time throughout, slowing only at the instant of impact |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is.

- Request: "I want to make a Chinese-style comic drama where the heroine has a special ability, but using it costs her."
- Settled values: Chinese animation style, 90 seconds, a 12-episode trial run first, native audio; with a per-generation cap of 15 seconds → 6 clips per episode.
- Rule card: touching an object lets her hear the last sentence its previous owner said; the cost is that each listen makes her forget one of her own memories; the limit is not revealed until after episode 40.

| Time | Section | Picture and sound |
|---|---|---|
| 0–3 s | The rule peeks out | Xiao He, a pawnshop apprentice, touches a brass lock; a woman's voice sounds at her ear, "don't open the door"; her fingers freeze |
| 3–15 s | Situation and cost | The manager wants her to appraise a batch of antiques of unknown origin within three days, or the pawnshop goes to the moneylender; without the ability she cannot tell real from fake, and each use makes her forget a piece of her memory — she can no longer remember her mother's face |
| 15–45 s | Win the first small round | She identifies a fake and exposes the moneylender's man in public, taking back the pawnshop deed |
| 45–70 s | The rule bites back | She has forgotten what the manager looks like and hands the deed to a moneylender thug posing as the manager |
| 70–90 s | The opponent strikes back | The moneylender's young master walks in with the deed, and he also holds an identical brass lock — can he hear it too? |

Action timeline and physics of the shot where the rule peeks out (excerpt):

```text
【Action timeline】Shot 1 — (0.0–4.0 s) Camera position and composition locked, close-up of Xiao He's right hand and the brass lock. 0.5 s Her fingertip touches the lock face; 1.0 s A woman's voice off-screen says in a low voice: "Don't open the door."; 1.6 s Her fingers stop, knuckles turning white; 2.8 s She slowly withdraws her hand half an inch, and the brass lock stays where it was. 4.0 s Hard cut.
【Physics】The brass lock has a thin layer of green rust; where the fingertip pressed, a bright streak remains; the lock body is heavy and does not move when she withdraws her hand.
【Dialogue】Off-screen female voice (1.0–1.6 s): "Don't open the door." No one in the picture speaks; Xiao He's lips stay closed.
```

The most common mistake: using subtitles to explain nouns such as "object-reading technique". Letting the audience see her touch the lock, hear the voice and stop her hand is clearer than any subtitle.
