# Title sequence package

Build reusable packaging assets: opening, logo animation, end card, transitions and corner badges. Test: take the second film and apply it directly, without changing a single pixel. If it cannot be reused on a different film, it is a work, not an asset.

## Applies / does not apply

- Applies: a fixed opening and closing for a brand, column, account or series.
- Does not apply: one-off event opening → `../documentariesAndEvents/eventOpening.md`; trailer → `trailer.md`; overall film style (decided at step two of the process); motion poster → `animatedPoster.md`.

## Must ask before starting

1. Is there a brand guideline with logo vector, fonts, color values and safe margins? — if not, first make a one-page minimum spec (logo minimum size, safe margin, main colors).
2. Where will it be used: opening, ending, transitions, corner badge, or all of them, and which ratios? — decides the asset set and layouts.
3. Is a sonic logo needed, and how long? — decides audio.
4. Who can use it and how; is a usage guide needed? — decides template and delivery package.

If there is no answer, use a 4-second opening, three end-card tiers, horizontal/vertical/square ratios and a sonic logo of at most 3 seconds. If the creative direction cannot be drawn out, offer two versions to choose from. State that defaults can be overridden.

## What makes it work

- Opening beats: Trigger → Establish → Hold → Close. One action or sound grabs attention without showing the logo first; graphics unfold from the center bringing in brand colors and fonts; the complete logo holds long enough to read; the close leaves a tail for dissolving into the main content, never a hard cut to black.
- Opening duration is about 4 seconds for regular use, up to 8 seconds for brand films; longer gets skipped.
- End card beats: Appear → Hold → Dissolve, with three duration tiers: short (about 1.5 seconds, for social material under 30 seconds), standard (about 3 seconds), cinematic (about 5 seconds, for brand films, narrative content and documentaries). The 1.5-second tier is shorter than common video-model minimum clips; check the current model schema and, below its minimum, build it with motion graphics and vector compositing only. Make all three tiers at once so later films do not need a rebuild.
- Hard constraints: animation starts from the center; the sonic logo lands on the same frame as the image; a brand-specific transition is used once per film, not stacked; logo and text stay inside generous safe margins clear of bottom info bars and platform UI; each ratio is re-laid out rather than cropped, because cropping cuts the logo or text.
- The end card dissolves into the main content without a hard edge.
- Shared writing, reference-sheet, lighting, prompt and sound rules follow [script and voice-over](../../methods/scriptsAndNarration.md), [asset design](../../methods/assetDesign.md), [light and color](../../methods/lightingAndColor.md), [prompt writing](../../methods/promptWriting.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- The opening relies on motion graphics, not generation. Generation only makes reusable material backgrounds (metal, paper, glass) and background atmosphere without text or logo because a model-drawn logo is always wrong; the final logo and lettering are vector composited in post.
- Short end-card tiers do not use generation because they fall below model minimums. Write material clips with only style, lighting and the physical behavior of the material; write brand colors as proportions and keep the clip description constant across films so one brand does not drift between assets.
- Lock the logo aspect ratio: never stretch, recolor or add shadows to it, because a distorted or recolored logo breaks the brand. Put the corner badge in the upper right, clear of bottom subtitles and platform interface areas so it does not fight the main text.
- Keep the sonic logo on a separate audio track, synced to the frame, so main music does not cover it and the sting lands with the image; let main music enter after the opening ends. The transparent-background version must have no dirty edges on any background color or it shows a halo when composited.

## Assets and reference sheets

The reusable assets are the brand guideline (logo vector including monochrome, color values, fonts, minimum size and safe margins), an editable template project with changeable text and colors, the sonic logo as separate audio, a size-output list, and a usage guide; no character or scene sheets are made.
