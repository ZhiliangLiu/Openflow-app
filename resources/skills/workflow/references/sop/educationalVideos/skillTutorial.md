# Skill tutorial

What is delivered is **something one person can follow and reproduce**. Criterion: turn off the narration and look only at the picture — can you keep up? If not, some step has no visible result. The enemy of the tutorial is skipping steps, so write every step as a three-piece set: **what to do (action) → what it becomes (visible result) → how to know it is right (judgment criterion)**.

## 1. Applicable / not applicable

- Applicable: software operations, handcrafts, repair, makeup, cooking, equipment use, movement essentials; content with a clear start and end where "whether it was done" can be verified.
- Not applicable: explaining principles and mechanisms → `scienceExplainer.md`; systematic courses with class hours, chapters and assignments → `courseVideo.md`; pure display of the finished product → `ecommerceAds/productVideo.md`; recording a process without teaching reproduction → `documentariesAndEvents/processDocumentary.md`; sports movement instruction → `sportsAndEvents/sportsTutorial.md`.
- **Premise: define the finished product first** — what it looks like when done, and what to use to judge that it is done. If this is unclear, all the following steps have no acceptance criteria.

## 2. Must-ask before starting

One at a time, each with two concrete options.

1. **What can they make after learning it?** "Change a faucet yourself, or brew a stable cup of pour-over?" — The definition of the finished product determines the step boundaries.
2. **What do they have on hand, and what are they missing?** — Determines whether to add a preparation list and alternatives.
3. **Which step is the hardest?** "Cannot twist it loose, cannot line it up, or cannot calculate the ratio accurately?" — The difficulty determines the time allocation.
4. **Shoot hand close-ups or full-body movements?** "Overhead shot of the hands, or a side camera on the full body?" — The two must not be mixed.
5. **Are there safety or failure costs?** "Will it scald, short-circuit, or ruin the material?" — If so, you must give advance warnings and a wrong-way demonstration.

If they say "you decide", settle: one verifiable finished product, overhead hand shot, 5 steps, give a wrong-way demonstration, 90 seconds, and state that this can be overturned.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Duration | 60–180 seconds | Split into episodes when there are many steps; do not compress by speeding up |
| Single step duration | 9–18 seconds | Over 18 seconds, split into two steps; under 9 seconds, merge into the adjacent step |
| Step count | 3–6 steps for a 90-second version | Step segment duration ÷ single step duration; over 6 steps, split into episodes |
| Camera | Mostly fixed, one camera per step | Camera movement only to follow the action |
| Subtitles | One line of action instruction + one line of result verification per step | Followable with the sound off |
| Speed change | Accelerate only for waiting and repeated segments, and label the multiplier | Key actions must be at original speed |
| Safety notice | Dangerous operations (electricity, fire, heights, chemicals, blades) get advance warnings; do not omit safety steps | |

## 4. Structure

90-second baseline; the step segment holds 3–6 steps:

| Segment | Duration | Proportion | What this segment must accomplish |
|---|---|---|---|
| Finished product first | 0–9 seconds | 0–10% | Show the finished look first + one sentence "how many steps it takes" |
| Preparation list | 9–18 seconds | 10–20% | Tools, materials and alternatives laid out at once |
| Steps 1–N | 18–72 seconds | 20–80% | Three-piece set per step; difficult steps get two cameras or slow motion |
| Wrong-way demonstration | 72–81 seconds | 80–90% | Show the most commonly made mistake once, then say how to recover |
| Verification and extension | 81–90 seconds | 90–100% | How to judge it is done; "you can stop here" or "what to do next" |

Three-piece set example: "Turn counterclockwise all the way → the valve body no longer leaks → wipe around with a tissue; there is no water mark on the paper".

Three hard constraints: every step has a visible result and a judgment criterion; the hardest step gets a close-up or slow motion; dangerous segments are not accelerated.

## 5. Asset list

| Asset | Needed | Must make a sheet | Description |
|---|---|---|---|
| Hands / operator | Required | Yes (hands and forearms only is fine) | The same pair of hands, the same cuffs; no swapping across shots |
| Workbench / work surface | Required | Yes (a separate version for the overhead viewpoint) | Table material, base color and boundary fixed |
| Tools | Required | Make a sheet for key tools | Model, color and wear consistent |
| Materials | Required | One version each for the before, during and after states | The value of a tutorial is in the "change"; the states must be discernible |
| Finished product | Required | Yes | The same one used at the start and end |
| Wrong-way demonstration | Needed when there is an error segment | Variant sheet | Same composition as the correct version, for easy comparison |

Software tutorials use real screen recording as the mainline, and do not generate interfaces; physical tutorials use live action as the mainline when available, with generation filling in schematics and hard-to-film angles.

## 6. Methodology calls

The following files are all in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and voice-over](../../methods/scriptsAndNarration.md) 1, 2, 4, 5 | Produce step cards: one line of action + one line of visible result + one line of judgment criterion per step; a step you cannot fill in three lines for is not yet thought through |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1, 3 (props), 7 (variants); [Light and color](../../methods/lightingAndColor.md) 3, 6 | Make variants for the three material states; even light on the work surface, no hard shadows blocking the operation area |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 4, 8; [Shot design](../../methods/shotDesign.md) 2, 4, 7; [Performance and movement](../../methods/actingAndMovement.md) 5, 10 | One camera per step, written within the shot in three beats "enter → operate → stop at the result"; for overhead shots fix "which side of the frame the hand enters from and where it starts"; give the overhead shot a height ("40 cm straight down from the work surface"); fixed camera by default |
| S5 | [Generation and revision](../../methods/generationAndRevision.md) 1 | Do the hardest step first; add the simple steps once it is clear |
| S6 | [Sound](../../methods/sound.md) 9; [Script and voice-over](../../methods/scriptsAndNarration.md) 4, 6 | One line of voice-over per step, each ≤ 20 characters, 0.3–0.5 seconds between sentences; key numbers (temperature, duration, ratio) get their own screen |

This category does not use: story and drama.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Get the finished product definition + judgment criterion first; check the operation path of the current version of the tool or software | Specifications |
| S1 | Step cards → voice-over script | Step cards + voice-over script |
| S2 | Inventory hands, work surface, tools, three material states and finished product | Asset table |
| S3 | Make the workbench and hands sheets first; three material states | Adopted assets |
| S4 | One camera per step, camera positions fixed before starting | Storyboard prompts |
| S5 | Do the difficult steps first, then the simple ones; splice screen recording and generation | Rough cut |
| S6 | Instruction subtitles, key number screens, voice-over | Mixdown version |
| S7 | Section 8 checklist + follow-along test (find someone who has not done it, have them follow along, record which step they get stuck at) | Finished film |

## 8. Acceptance checklist

- [ ] The first 9 seconds give the finished product and "how many steps it takes"
- [ ] The preparation list is complete; missing items have alternatives
- [ ] Every step has a visible result and a judgment criterion
- [ ] 3–6 steps, each 9–18 seconds
- [ ] The hardest step has a close-up or slow motion
- [ ] There is one wrong-way demonstration and a recovery method
- [ ] The camera is stable, with no meaningless camera movement
- [ ] Dangerous operations have advance warnings; safety steps are not omitted
- [ ] Watchable with the sound off; key numbers have subtitles
- [ ] In the follow-along test, nobody gets stuck at the same place

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Viewers get stuck at step 3 | The author thought it was "obvious" and skipped a step | Add the intermediate action, split one step into two; add "how to know it is right" |
| The hand appears and disappears | The starting position was not fixed | In every shot write where the hand enters from, the starting position and the leaving direction |
| The work surface jumps | No work surface sheet, or the base color changes every shot | Make a work surface sheet; fix the work surface within one episode |
| All steps correct, but the result differs | Omitted conditions such as temperature, force and model | Write the implicit conditions as subtitle numbers |
| An accident happened | No warning given, only the correct way shown | Advance warning + wrong-way demonstration + recovery |
| Too long; nobody finishes it | Details laid out flat | 3–6 steps for the mainline in one episode; advanced content in a separate episode |
| The tool changes to a different one in frame | Shot in several sessions, grabbed the wrong tool | Fix the model and color in the tool sheet; use the same one for pickups |
| Viewers buy the wrong accessory | No model or size given | State the model, size and how to check them in the preparation list |

## 10. Example

The example only demonstrates usage, not a template; write the project content according to reality.

- Requirement: "Teach everyone to replace a leaking faucet cartridge themselves."
- Settled values: the finished product is "after closing, the outlet does not drip within 1 minute"; overhead hand shot; 4 steps; give one wrong-way demonstration; 90 seconds.
- One sentence: with the sound off, looking only at the picture, one can still follow along and finish the replacement.

Step cards (an S1 output; step segment 18–72 seconds, 4 steps at about 13 seconds each):

| Step | What to do | What it becomes | How to know it is right |
|---|---|---|---|
| 1 | Close the water inlet angle valve under the sink | Open the faucet; the water flow thins and then stops | Fully open it and there is still no water |
| 2 | Pry off the handle's decorative cap, unscrew the screw, remove the handle | The cartridge's brass nut is exposed | The nut is fully exposed and not hidden by the handle |
| 3 | Use a wrench to turn out the old cartridge counterclockwise | The old cartridge is removed | Old and new cartridges side by side, with the same tooth count and length |
| 4 | Insert the new cartridge, tighten clockwise, put the handle back, open the angle valve | The faucet delivers water normally | Within 1 minute after closing, there is no drip at the outlet |

0–9 seconds show the finished product first: a close-up of the closed faucet, subtitle "no drip for 1 minute, replaced in 4 steps"; 72–81 seconds the wrong-way demonstration: unscrewing the nut without closing the angle valve, water sprays out, immediately screw it back and close the angle valve.

The most easily made mistake: the preparation list says only "buy a cartridge". State how to check the model: count the teeth on the old cartridge, measure its length, then buy.
