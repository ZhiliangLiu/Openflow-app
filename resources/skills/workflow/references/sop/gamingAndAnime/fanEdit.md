# Derivative mashup

Use someone else's images to say your own thing. There is only one thesis, and the film must contain "what you added"—commentary, reconstruction, counterpoint, or rhythm; stitching original clips together alone does not count as derivative work.

## 1. Applicable / not applicable

- Applicable: re-editing existing works (game PVs, CG, gameplay, animation, film and TV, official material): beat-synced edits, thematic and character-focused mashups, plot reconstruction, stunts, AMVs; vertical 15–90 seconds, horizontal 1–3 minutes.
- Not applicable: official material → `gamePromo.md`; your own gameplay → `gameplayEdit.md`; original characters as the main subject → `characterShort.md`; explaining a work clearly → `educationalVideos/filmCommentary.md`; pure re-uploads or full-length clips → do not make.
- The main line is editing; generation only fills transitions, illustrative parts, and personal expression.

## 2. Must-ask before starting

One at a time; skip what is already known.

1. What is this film's "thesis": a character, a relationship, or an emotion?—only one per film.
2. What original or official footage do you have?—this determines how densely you can cut.
3. Which song, and roughly how fast?—music determines structure and cut points.
4. How long: vertical 15–90 seconds, or horizontal 1–3 minutes?

If both answers are "whatever", settle on conservative values: vertical 60 seconds, and explain that it can be overridden; if the thesis cannot be elicited, give two concrete directions to choose from.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Duration | Vertical 15–90 seconds; horizontal 1–3 minutes | One thesis per film |
| Single source segment | Mostly 1–3 seconds; 4–6 seconds for emotional passages; no segment over 6 seconds | |
| Quoted material total | ≤ 2/3 of the film; do not play key plot, endings, or reversals in full | Preserve suspense so people want to watch the original |
| Music | Choose the song first; tempo determines sections and cut points | |

## 4. Structure

60-second vertical beat-synced mashup:

| Section | Duration | Proportion | What this section must accomplish |
|---|---|---|---|
| Hook | 0–6 s | 0–10% | The most intense frame + a 3–7 character theme line; give emotion before information |
| Establish the rule | 6–15 s | 10–25% | One subtitle tells the audience "this is about what"; from then on, do not drift |
| Build | 15–42 s | 25–70% | Cut on strong beats, push on weak beats; rotate material and layer the emotion |
| Burst | 42–54 s | 70–90% | Chorus or climax; give the longest passage to emotion |
| Resolution | 54–60 s | 90–100% | Return to the opening to form a loop, or end on a rhetorical question |

Horizontal versions convert at the same proportions.

Three hard constraints: one film has only one thesis; music determines structure, not the reverse; do not play key plot, endings, or the biggest highlight in full—the goal is for viewers to "want to watch the original" after finishing.

## 5. Asset list

| Type | Notes |
|---|---|
| Material library | Named by source, character, and emotion; record source and duration for each segment |
| Music | Note the tempo and section beats |
| Sound effects | Accents, transition sounds |
| Subtitle template | 4–7 words at a time |

When generated pick-up shots are used for transitions or illustration, align them with the original's color tone and rhythm.

## 6. Methodology calls

The following files are all under `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1 | Choose the song first, then write one thesis sentence, then list material; if the three do not match, change the song |
| S2–S3 | — | Sort material into buckets by character and emotion; do not make asset boards |
| S4 | [Shot design](../../methods/shotDesign.md) 4; [Prompt writing](../../methods/promptWriting.md) 2 | Write prompts only for added transitions and illustrative shots; write a beat map against the tempo and mark each segment's duration |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Rough arrangement → beat sync → speed changes → transitions; replace weak shots directly instead of forcing them in |
| S6 | [Sound](../../methods/sound.md) 3 | Music leads; sound effects punctuate the theme |

Not used in this category: story and screenwriting, asset design, performance and action, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Define the thesis and duration | Specification table |
| S1 | Song + thesis sentence + material list | Three items |
| S2 | Inventory and bucket the material | Material table |
| S3 | Do not do | — |
| S4 | Beat map (with each segment's duration); pick-up shot prompts (may be empty) | Beat map |
| S5 | Rough arrangement → beat sync → speed changes → transitions | Rough cut |
| S6 | Music, sound effects, subtitles | Final film |
| S7 | Section 8 checklist | Final film |

## 8. Acceptance checklist

- [ ] Duration matches section 3
- [ ] Quoted material total ≤ 2/3 of the film; single segment ≤ 6 seconds; key plot and the biggest highlight are not played in full
- [ ] The thesis can be stated in one sentence, and there is no second one in the film
- [ ] Cut points land on strong beats; the middle builds progressively

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Pile of material with no theme | Picking images before deciding what to say | Write the thesis first, then select material by the thesis |
| One rhythm throughout | Only cutting on every beat | Densify the middle, hold a long shot in the chorus, leave space at the end |
| Looks like an official trailer | Copying the official tone and packaging | Add a personal expressive viewpoint and replace the official text cards |
| Viewers do not go watch the original | All the highlights were shown | Cut until they "want to watch" |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to the actual case; the game is illustrative.

- Request: "I want to make a supporting-character mashup using a certain game's story cutscenes."
- Settled values: vertical 60 seconds.
- Thesis: "Every time this supporting character appears, he takes a blow for the protagonist."

Beat map: 0–6 seconds his first interception, 2 seconds; 6–15 seconds subtitle "he always stands in front"; 15–42 seconds five interceptions rotate, each 1–3 seconds; 42–54 seconds the chorus holds his backward glance at the protagonist, 4 seconds; 54–60 seconds return to the first interception.

The most common mistake: playing the entire highest-highlight section of the official animation in the burst. Cut until "you want to watch the original".
