# Title sequence package

There is only one criterion: **take the second film and apply it directly, without changing a single pixel.** What is delivered is reusable assets: opening, logo animation, end card, transitions, corner badges. Make it once well, and every later film saves that work.

## 1. Applicable / not applicable

- Applicable: fixed opening and closing for a brand, column, account, or series.
- Not applicable: one-off event opening → `documentariesAndEvents/eventOpening.md`; trailer → `trailer.md`; overall film style (decided at step two of the process); motion poster → `animatedPoster.md`.
- **One-sentence criterion: can it still be used directly on a different film?** If not, you are making a work, not an asset.

## 2. Questions to ask before starting

One at a time.

1. **Is there a brand guideline?** Logo vector, fonts, color values, safe margins. — If not, first make a one-page "minimum spec" (logo minimum size, safe margin, three main colors).
2. Where will it be used: opening, ending, transitions, corner badge, or all?
3. Is a sonic logo needed? How long?
4. How many ratios? Any ultra-wide?
5. Who can use it, and how: is a usage guide needed?

If unanswered, apply conservative values: 4-second opening, three end-card tiers, horizontal/vertical/square ratios, sonic logo ≤ 3 seconds, and state that it can be overridden.

## 3. Specifications

| Item | Duration | Where used | How to make it |
|---|---|---|---|
| Opening | 4 seconds | Regular columns, account openings | Material background can be generated; logo composited as vector |
| Opening · brand film | 8 seconds | Brand films, launch events | 8 seconds max; longer and viewers skip |
| End card · short | 1.5 seconds | Social material under 30 seconds | Shorter than the generation minimum; use motion graphics and vector compositing only |
| End card · standard | 3 seconds | Videos over 30 seconds | Same as above |
| End card · cinematic | 5 seconds | Brand films, narrative content, documentaries | Material can be generated; logo composited as vector |

| Item | Starting value | Notes |
|---|---|---|
| Ratio | Three sets: horizontal, vertical, square, each re-laid out | Do not crop edges |
| Safe area | ≥ 5% on all four sides, avoiding the bottom info bar | |
| Sonic logo | ≤ 3 seconds, separate audio track | Not mixed with other sound |

## 4. Structure

Opening:

| Segment | Percentage | 4 seconds | 8 seconds | What this segment must accomplish |
|---|---|---|---|---|
| Trigger | 0–10% | 0–0.4 s | 0–0.8 s | One action or one sound grabs attention; do not show the logo first |
| Establish | 10–60% | 0.4–2.4 s | 0.8–4.8 s | Graphics unfold from the center, bringing in brand colors and fonts |
| Hold | 60–85% | 2.4–3.4 s | 4.8–6.8 s | The logo appears complete and holds so people can see it |
| Close | 85–100% | 3.4–4 s | 6.8–8 s | Leave a tail for dissolving into the main content; do not hard cut to black |

End card: appear 0–20% (logo emerges from brand color or key visual) → hold 20–80% (fully clear, held long enough) → dissolve 80–100% (dissolve into the main content, no hard edge); the 1.5 / 3 / 5 second tiers use the same percentages.

Four hard constraints: animation starts from the center; the sonic logo is on the same frame as the image; a brand-specific transition is used once per film, not stacked repeatedly; all three end-card tiers are made at once.

## 5. Asset list

| Asset | Needed? | Acceptance standard |
|---|---|---|
| Brand guideline | Required | Logo vector (including monochrome), primary and secondary color values, fonts, minimum size and safe margins |
| Sonic logo | Required | ≤ 3 seconds, separate audio |
| Template project | Required | Editable text and colors; the client can change it too |
| Size output list | Required | File name, duration, format for each ratio |
| Usage guide | Required | Who can use it, how, and what must not be changed (stretching, recoloring, adding shadows) |

The opening basically does not rely on generation; it relies on motion graphics. Generation only makes material backgrounds (metal, paper, glass) and background atmosphere, **with no text or logo** — a model-drawn logo is always wrong; the final logo is always composited as vector.

## 6. Methodology references

Files below are in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 6 | Do not write a storyboard; write a frame-by-frame table: at which frame the logo reaches which position, and how many frames it holds |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 | Do not make character or scene sheets; make the template project and motion styles for the three duration tiers |
| S4 | [Light and color](../../methods/lightingAndColor.md) 4, 5, 6; [Performance and action](../../methods/actingAndMovement.md) 11; [Prompt writing](../../methods/promptWriting.md) 2 | Material clips write only style, lighting, and the physical behavior of materials; write brand colors as proportions; make the material clip description a constant, reused across films |
| S5 | [Generation and rework](../../methods/generationAndRevision.md) 1 | Make the horizontal master first; derive other ratios only after it holds |
| S6 | [Sound](../../methods/sound.md) 3 | Sonic logo synced to frame, error ≤ 1 frame |

The art-style text is frozen at step two of the process; freeze it once per brand, and reuse it across films.

This category does not use: story and dramaturgy, segmentation and assembly, or the performance part of performance and action.

## 7. Production workflow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Collect the guideline (if unavailable, make a minimum spec first); decide the tiers | Guideline + specs |
| S1 | Frame-by-frame table | Frame-by-frame table |
| S2 | Inventory logo vector, fonts, and [sonic logo](../../methods/sound.md) | Material table |
| S3 | Template project and motion styles | Styles |
| S4 | Prompts for materials and background atmosphere | Material prompts |
| S5 | Generate material clips + composite motion graphics; horizontal master → other ratios | Each item in each ratio |
| S6 | Sync [sonic logo](../../methods/sound.md) to frame; align loudness | Version with sound |
| S7 | Deliver transparent-background and background versions; write usage guide; register in the version table | Delivery package |

## 8. Acceptance checklist

- [ ] Opening 4 seconds (brand film 8 seconds), no more than 8 seconds
- [ ] All three end-card tiers present
- [ ] All three ratios laid out separately; logo and text are not cut
- [ ] Logo not stretched, recolored, or shadowed; safe margin ≥ 5% on all sides
- [ ] Sonic logo on the same frame as the image
- [ ] Transparent-background version has no dirty edges on any background color
- [ ] Generated material clips carry no text or logo; short end cards do not use generation
- [ ] Usage guide attached

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Logo stretched and deformed | Aspect ratio not locked | Lock the ratio, scale within the safe area |
| Animation overpowers the brand | Too many moves | Reduce to 1–2 moves and let the logo hold long enough |
| Only one ratio | Cutting corners | Make all three ratios at once |
| Sound later than image | Not synced | Set the sound first, then the image ending |
| Every film needs a redo | No template | Make it a template project plus usage guide |
| Corner badge fights the main subtitles | Badge position does not avoid the subtitle area | Put the badge in the upper right, away from bottom subtitles and platform interface areas |
| Sonic logo covered after a music change | Sonic logo and music mixed on one track | Keep the sonic logo on a separate track; main music enters after the opening ends |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to reality.

- Requirement: "我们做美食账号，想要一个每期都能用的片头。" ("We run a food account and want an opening usable in every episode.")
- Values: brand guideline: primary orange, secondary dark gray; 4-second opening + three end-card tiers; sonic logo is a 2.5-second sizzle as food hits the pan; horizontal, vertical, and square ratios.

Frame-by-frame table (S1 output, 4 seconds = 120 frames at 30 fps):

| Frame | Segment | What happens |
|---|---|---|
| 0–12 | Trigger | Sonic logo starts at frame 0; a flame lights at the center of the frame |
| 12–72 | Establish | The flame unfolds from the center into an orange circle; the column name lands character by character |
| 72–102 | Hold | The logo holds complete |
| 102–120 | Close | The circle shrinks to the upper right corner into a corner badge and dissolves into the main content |

Generation makes only one material background: a close-up texture of a cast-iron pan surface, warm light from the upper left, with no text or logo in the frame; the logo, column name, and corner badge are all vector composites.

The easiest mistake: asking the model to generate a "title sequence with a logo". Text and logos will always be drawn wrong; let the model produce only material.
