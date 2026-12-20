# Event opening film

An opening film played on site—annual meetings, product launches, forums, award ceremonies, trade shows—between "the lights go down" and "the host speaks". It is a stage device that works for one evening, one screen, one moment. Criterion: in that gap, does the audience look up at the screen?

## Applies / does not apply

- Applies: a 3–6 minute main film plus a separate 90–120 second short version for the venue's large screen.
- Does not apply: post-event communication → `references/sop/documentariesAndEvents/annualEventRecap.md`; external brand storytelling → `references/sop/promotionalVideos/companyPromo.md`; online launch → `references/sop/promotionalVideos/productPromo.md`.
- Criterion: if you take away that screen and that moment, does this film still need to exist? If not, it is an event opening.

## Must ask before starting

1. What are the physical ratio and pixel dimensions of that screen? Ask for specific numbers, not "high definition". — sets the film's aspect ratio and overrides the project default; there is no conservative value, so do not start without it.
2. How many seconds run from the lights going down to the host's first sentence? — sets the film length backward from the run of show.
3. Who plays it on site, on what equipment, with what rehearsal—and is a corner-logo version or a second screen/livestream needed? — decides deliverables, safe area, and rehearsal.
4. Should the film announce results (numbers, awards, names), and who signs off the sources? — decides whether claims and names can appear.

Conservative defaults if unanswered: 4-minute main film + 105-second short version, the four-version set (long/short × with/without corner logo) + a music-free audio track; screen parameters have no conservative value. State they can be overridden.

## What makes it work

- Deliver the version matrix together: long with corner logo, long without, short with, short without, and a music-free audio track; the short takes its content from the long without reshooting. End card holds the last frame 2–3 seconds; safe area is laid out separately for the actual screen ratio, not a 16:9 template.
- Structure (4-minute baseline): Open → Set the tone → Story one → Story two → Lift → End card. For 3 or 6 minutes keep the end card fixed and take the difference out of the lift, scaling the rest. The short version keeps the same beats compressed: open, set the tone, one number plus one person's story, lift, end card.
- Live-action sections and graphic sections alternate: all live action looks flat on an ultra-wide screen, all graphics feel empty. Cut density follows screen width—on an ultra-wide screen the eye travels horizontally, so cut more slowly than for 16:9.
- Open with one heavy accent and one image so people know it has started; the first 15 seconds need a "thing", not a logo animation. The main image must be legible in the first 3 seconds while the lights are down. The end card is theme lettering + logo, held; do not add "thank you for watching".
- Rehearsal is not optional: test the file on the venue's actual player/ratio, test sound against the venue PA rather than headphones (a full house absorbs sound, so allow headroom), keep a copy on two media, and write "the host speaks N seconds after the end" into the timeline for host and director.
- Methods: [script and voice-over](references/methods/scriptsAndNarration.md), [asset design](references/methods/assetDesign.md), [segmentation and assembly](references/methods/segmentationAndAssembly.md), [shot design](references/methods/shotDesign.md), [prompt writing](references/methods/promptWriting.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- Check the active model schema or Inspector UI for supported aspect ratios and generation limits: models usually cap aspect ratio at 21:9. For 32:9 and 6:1 screens, generate at the widest supported ratio (for example 21:9) and extend left and right in post, or keep the whole segment in live action and graphics; composing for 16:9 center and then cropping and stretching flattens people. Check the file's actual display ratio, because a player window's shape can differ from the screen.
- Do not hand numbers or slogans to the generation model; composite them in post because generators garble small text and brand marks.
- Generated images are only for graphic sections and atmosphere shots live action cannot cover. The corner logo, theme lettering, and annual numbers are real assets: logo and lettering are vector graphic assets in post (two sets, with/without corner logo, positioned for the screen's ratio), numbers need a source and signatory, and the screen parameter sheet is signed by the client. Keep logo placement and type size consistent across segments; never generate a substitute for real people's faces.
- Pitfalls: stretched 16:9 people or text (lay out at the real screen ratio); text hugging the edge from a 16:9 safe area (define the safe area for the ultra-wide frame); a film longer than the run of show (cut sections, not the end card, so the closing cue holds); delivering only one version (deliver the full set plus music-free audio track); leaving the host nothing to pick up after the end card (write the host's entry cue into the timeline).

## Assets and reference sheets

The required references are the signed screen parameter sheet (physical size, pixels, display ratio, brightness, player model), the brand corner-logo/theme-lettering vectors, and the annual numbers with sources; no character sheets are made. Real assets are venue and people footage, brand graphics, and numbers.
