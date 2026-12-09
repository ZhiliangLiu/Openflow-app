# Product video

Answer one question: **what does this thing look like, how big is it, what is it made of, how is it used.** It is not responsible for making people remember the brand, nor for using a real person to persuade them to buy. The test is hard: after watching, can they say "how big, what material, and how it differs from others".

## 1. When it applies / when it does not

- Applies: platform main-image product videos, product-page videos, product-card videos in recommendation feeds; showing appearance, structure, material, dimensions, accessories and usage; one SKU, or variants of the same item with an unchanged body (different colour or size).
- Does not apply: building trust through a real person talking to camera → `salesPitch.md`; traffic-buying material whose only goal is a 3-second intercept and conversion → `feedAds.md`; brand tone-setting → `brandAds.md`; a pure how-to demonstration where the product is only a prop → `educationalVideos/skillTutorial.md`.
- **One-sentence test: watched muted, can you still say "what it is, how big, what material"?**

## 2. Must-ask questions before starting

One at a time, each with two concrete options; skip what you already know.

1. **Which three things should the viewer be able to say afterwards?** "For example 1.2 L capacity, 316 stainless steel liner, dishwasher safe." — This sets the section proportions; more than 5 items must be cut.
2. **Is there a real object to film, or only images and specs?** — This decides live action versus generation, and whether specs dare go on screen.
3. **How long: a 15-second short, a 30-second standard, or a 60-second detailed version?** — This decides how many shots each selling point gets.
4. **Do you need one set of material in several sizes (vertical, square, horizontal)?** — This decides the composition margins.

If the answer is "you decide", settle on: 15–30 seconds, three selling points, a real object available, two aspect ratios, and state that these can be overruled.

## 3. Specifications

| Item | Starting value | Note |
|---|---|---|
| Duration | 15–90 s, main body 15–45 s | Choose the tier by how complex the selling points are |
| Quantity | Usually at most 5 videos per product | The first few placements matter most |
| Selling points | 3 | 1–2 shots per selling point |
| Image-quality discipline | The first frame is not a full-screen solid colour; no screen flicker; no large solid-colour borders; no stretching or warping; not completely silent | |

## 4. Structure

30-second baseline:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| Establishing full view | 0–2 s | 0–6.7% | See at a glance what it is and how big; the angle that most feels like "the object is in front of you" |
| Three selling points | 2–11 s | 6.7–36.7% | One group of shots per selling point: full view for position, close-up for evidence; ordered by how much users care |
| Dimensions | 11–15.5 s | 36.7–51.7% | Give a comparable reference (a hand, A4 paper, a common similar object) |
| Material detail | 15.5–20 s | 51.7–66.7% | Surface finish, seams, texture, thickness; close enough to see the craft |
| Usage scene | 20–26 s | 66.7–86.7% | How it is used in a real environment; real scene light |
| Close | 26–30 s | 86.7–100% | Back to the full view or the key visual; add one line of specs or what is in the box; no slogans |

The 15-second tier keeps the absolute durations of the establishing shot and the close, and compresses the rest proportionally.

Three hard constraints: change information every 2–3 seconds, because a pause longer than 4 seconds makes viewers decide "nothing new here"; dimensions must have a reference object; the product colour is its true colour, not a colour tinted by scene light.

## 5. Asset list

| Asset | Needed | Must make a board | Note |
|---|---|---|---|
| Product | Required | Yes (2×2 prop board) | Decides whether the whole film is "the same thing" |
| Product variant | Only for colour or size changes | One board per variant | New state, new name |
| Usage scene | Needed if there is a scene section | Recommended | One per scene |
| Hand model | Needed for holding and worn effect | Board for the hand only | |
| Reference object | Needed if there is a dimensions section | No | Use real common objects; do not fake proportions |
| Box contents | Needed if there is an unboxing section | Recommended | Align item by item with the real list |

With a real object available, material and detail shots prefer live action; the product's appearance in generated shots must reference the same product board.

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 2, 6, 8 | The output is not a script but a "selling point → evidence shot → reference object" mapping table; dialogue is optional |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 3 (props), 4 (prop boards), 6; [Structure rules/assets](../../methods/formatRules/assets.md) 5; [Light and colour](../../methods/lightingAndColor.md) 1 | Make and accept the product board first; give exact copy for text or leave it blank; warm light in a scene reference must not become the product's colour |
| S4 | [Shot design](../../methods/shotDesign.md) 2, 7, 8; [Performance and movement](../../methods/actingAndMovement.md) 11; [Prompt writing](../../methods/promptWriting.md) 1 | Product shots prefer eye level + medium-telephoto to avoid wide-angle distortion of proportions; write the relative positions of reference object and product as fixed; write each material's visible response (brushed metal has a direction, frosted plastic lets light through but hides the inside), not "premium texture" |
| S5 | [Generation and revision](../../methods/generationAndRevision.md) 1 | Produce a 3–5 second material test shot first, confirm material and colour, then batch |
| S6 | [Sound](../../methods/sound.md) 2; [Script and narration](../../methods/scriptsAndNarration.md) 6 | Subtitles carry only specs, selling-point keywords and promotion details; add room tone, never complete silence |

Not used for this category: story and screenwriting; the performance part of performance and movement.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Lock duration, ratios and quantity per section 3; the three selling points are mandatory | Specification sheet |
| S1 | Selling-point table + shot mapping table | Selling-point shot table |
| S2 | Inventory product, variants, scenes and reference objects | Asset table |
| S3 | Make and accept the product board first | Adopted assets |
| S4 | One group of shots per selling point, 1–2 shots per group | Storyboard prompts |
| S5 | Material test shot → batch; splice live action with generation | Rough cut |
| S6 | Subtitles, room tone, uniform loudness | Mixed version |
| S7 | Accept per section 8, exporting each ratio separately | Finished versions |

## 8. Acceptance checklist

- [ ] All three selling points can be pointed out in the picture and match the real object and specs
- [ ] The dimensions section has a comparable reference object, and proportions are not distorted by the lens
- [ ] The product colour matches the real object
- [ ] The first frame is not a full-screen solid colour, and the film never flickers
- [ ] Ratios match what was agreed
- [ ] Watched muted once, "what it is, how big, what material" is still clear
- [ ] The box contents match the real list item by item

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Looks like a render, not a real object | Wrote "premium texture" and "studio light", not material response | Write surface finish and physics per material; add justified signs of use |
| Dimensions are unclear | No reference object, or the reference object was enlarged | Put the reference in the same frame and fix the relative distance; use subtitles for the number when necessary |
| The shots look like different products | No product board, or the appearance rewritten per shot | Make the board; reference it per shot and delete long appearance descriptions |
| Selling points pile into a spec table | Ordered by the spec sheet | Re-order by how much people care; specs go into subtitles, not narration |
| The first frame is rejected | A solid-colour opening or a logo first frame | Change the first frame to the full product view and put the key visual at the end |
| The product shot has a rim light all round | Shot for "premium feel" | Write real scene light; use rim light only when the scene justifies it |
| The product in a generated shot is a size larger than the real one | No reference object, or its distance was not written | Put the reference and product in the same frame and fix the relative distance and size |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is.

- Request: "Make a product-card video for our 500 ml insulated bottle."
- Settled values: 30 seconds, three selling points, a real object available; deliver a vertical and a square version.
- One sentence: watched muted, you can still say "one-hand lid opening, still 60 °C after 6 hours, no fingerprints on the body".

Selling-point shot table (S1 output):

| Selling point | Evidence shot | Reference object | Time |
|---|---|---|---|
| One-hand one-button lid opening | Thumb presses and the lid springs open to 90° | The hand holding the bottle | 2–5 s |
| Still 60 °C after 6 hours | A thermometer goes into the mouth and the reading holds for 2 s (live action) | A wall clock showing 6 hours later | 5–8 s |
| No fingerprints on the body | Hand grips and releases; close-up of the matte body with no prints | A glossy bottle next to it showing prints | 8–11 s |

Remaining sections: 11–15.5 s into the side pocket of a commuter bag, a palm alongside for scale; 15.5–20 s close-ups of the lid thread and matte texture; 20–26 s one-handed opening and drinking on a rush-hour subway; 26–30 s back to the full view + "500 ml, cleaning brush included".

The usage-scene clip can be generated: the bottle's appearance references the product board, and the subway carriage is written with real ceiling lights and light from the windows; the thermometer reading clip must be live action.

The most common mistake: faking the 6-hour reading with a generated image. Readings can only be live action; if you cannot film it, drop that selling point.
