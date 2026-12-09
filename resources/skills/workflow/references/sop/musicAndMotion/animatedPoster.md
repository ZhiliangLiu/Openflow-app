# Animated poster packaging

**Make a poster move**: 3–5 seconds, one action, one loop point. It carries the information of a single frame, plus a little motion. Test: pausing on any frame still looks like a poster ready to publish; after one playthrough, the viewer can state the main title, the time, and the next step.

## 1. Applicable / not applicable

- Applicable: event announcements, new product launches, ticket and broadcast reminders, single animated images for social feeds and splash screens, first-frame motion for information feeds, multi-ratio derivations of one key visual.
- Not applicable: long-term brand intros → `titleSequence.md`; needs narrative → `trailer.md`; material beat sync → `beatSyncedMontage.md`.
- **Bottom line: without a key visual that stands on its own, do not animate**—only the nonsense would move.

## 2. Must-ask before starting

One at a time.

1. **On which frame does it finally rest? Which image is the key visual?**—the freeze frame is the cover; define it first.
2. Which ratios are needed (vertical, square, horizontal)?—recompose each one, do not simply crop.
3. Is the copy final? Are all four items present: main title, time, place, next step?
4. Is sound needed?—by default deliver both a silent and a sound version.

If they say "你看着办" ("you decide"), settle on: 5 seconds, vertical, one action, one silent and one sound version, and explain that it can be overridden.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Duration | 3–5 seconds (5 seconds baseline) | Attention drops noticeably past 10 seconds |
| Ratios | Three sets: vertical, square, horizontal; each recomposed | |
| Safe area | Keep key information away from the top and bottom 15% | Prevents edge information from being covered |
| Sound | Sound effect ≤ 3 seconds; loop with no tail; deliver a silent version too | |
| Authenticity | Use real cut-out product images (colors, logo, specifications match the real product); time and place match the copy exactly | |

## 4. Structure

5-second baseline:

| Section | Duration | Proportion | What this section must accomplish |
|---|---|---|---|
| Trigger | 0–0.75 s | 0–15% | One action or one exposure that grabs the eye |
| Information established | 0.75–3 s | 15–60% | The key visual unfolds; title and key information land |
| Freeze | 3–4.25 s | 60–85% | A fully clear frame, held for at least 0.5 seconds |
| Loop close | 4.25–5 s | 85–100% | Return to the first-frame state, connect to the loop without a flash |

The 3-second version scales down at the same proportions, with the freeze still at least 0.5 seconds.

Four hard constraints: only one action (zoom, displacement, and rotation all at once looks like a template); motion starts from the center or the subject; the loop point has no skipped frames; the freeze frame is the cover's first frame—a black first frame means the work is wasted.

## 5. Asset list

| Asset | Needed? | Notes |
|---|---|---|
| Copy hierarchy table | Required | Main title, subtitle, time, place, next step; five levels or fewer |
| Typeface | Required | One type family |
| Palette | Required | Three values: primary, background, accent |
| Logo | Required if one exists | Vector + monochrome version |
| Product image | Required for e-commerce | Real cut-out image; colors follow the real product |
| Safe-area template | Required | One per ratio |
| Sound effect | Optional | Separate audio file |

**Titles, times, prices, and QR codes are always added in post**, not generated. Generation only makes background textures and light effects (paper grain, brushed metal, light spots), one element per piece; do not generate a "finished poster".

## 6. Methodology calls

The following files are all under `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 3 | Write the information hierarchy table + action script: one action, one freeze, one loop point |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1, 4 (text rules for prop boards) | Treat the key visual as an asset: unchanged across ratios; make the freeze frame first, and allow motion only if the still stands on its own |
| S4 | [Light and color](../../methods/lightingAndColor.md) 4, 5; [Prompt writing](../../methods/promptWriting.md) 2 | Write prompts only for background elements; use only one layer of light, and do not let highlights eat the text; all ratios share the same background description |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3 | Produce the vertical master first, then derive other ratios |
| S6 | [Sound](../../methods/sound.md) 3 | Sync sound effects to frames |

Not used in this category: story and screenwriting, performance and action, segmentation and assembly.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Obtain the key visual, final copy, and ratio list | Specifications |
| S1 | Information hierarchy table + action script | Two tables |
| S2 | Inventory typefaces, image library, product images, logo, sound effects | Material table |
| S3 | Freeze frame | Freeze frame |
| S4 | Background texture and light-effect prompts | Background prompts |
| S5 | Background generation + layout compositing; vertical master → other ratios | Final films at each ratio |
| S6 | Sound effects, sound version and silent version | Two versions |
| S7 | Acceptance at each ratio; still-image cover | Delivery package |

## 8. Acceptance checklist

- [ ] Pausing on any frame still looks like a publishable poster
- [ ] States the main title, time, and next step within 3–5 seconds
- [ ] Only one action is used
- [ ] The loop connects start and end, with no skipped frames or white flash
- [ ] Each ratio is recomposed, not scaled; key information is inside the safe area
- [ ] Product image, price, time, and place match the real product and the final copy

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Looks like a PowerPoint animation | Too many elements and actions | Cut to one action; keep the rest static |
| Flashes during the loop | First and last states do not match | Use the first-frame state as the last frame, or add 2 transition frames |
| The cover is black | The freeze frame is not the first frame | Make the first frame the freeze frame |
| Text covered by the interface | Not laid out within the safe area | Recompose with the template |
| Copy is out of date | Copy version not locked | Check against the final copy before delivery |
| The still does not stand alone | Motion made before layout | First make the freeze frame a publishable poster, then add motion |
| The time says "this Saturday" | The copy has no specific date | Write the specific date and time |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to the actual case.

- Request: "A bookstore is holding a reading event and wants an animated poster to post on social media."
- Settled values: 5-second loop; vertical + square; silent and sound versions (one page-turn sound); copy final.

Information hierarchy table (S1 output):

| Level | Content |
|---|---|
| Main title | Night Reading · Session 12 |
| Subtitle | Finish one short story together |
| Time | December 14, 19:30 |
| Place | Second floor of a certain bookstore |
| Next step | Scan the code to register |

Action script: only one action—a desk lamp in the center of the frame goes from dark to bright. 0–0.75 seconds the filament lights up; 0.75–3 seconds the light spreads and the title and time land; 3–4.25 seconds freeze; 4.25–5 seconds the light returns to the first frame's brightness, connecting the loop.

The background paper texture is generated; the title, time, place, and QR code are all added in post.

The most common mistake: letting the text fly in from all sides while the lamp lights up. Do only one action; having the text appear with the light is enough.
