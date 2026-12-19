# Animated poster packaging

Make a poster move: one action, one loop point, a few seconds long. It carries the information of a single frame plus a little motion. Test: pausing on any frame still looks like a publishable poster, and after one playthrough the viewer can state the title, time and next step.

## Applies / does not apply

- Applies: event announcements, new product launches, ticket and broadcast reminders, single animated images for social feeds and splash screens, first-frame motion for information feeds, and multi-ratio derivations of one key visual.
- Does not apply: long-term brand intros → `titleSequence.md`; needs narrative → `trailer.md`; material beat sync → `beatSyncedMontage.md`.
- Without a key visual that stands on its own, do not animate—only nonsense would move.

## Must ask before starting

1. Which image is the key visual, and on which frame does it finally rest? — the freeze frame is the cover, so define it first.
2. Which ratios are needed? — each is recomposed, not simply cropped.
3. Is the copy final, with main title, time, place and next step present? — decides layout and what must not be generated.
4. Is sound needed? — by default deliver both a silent and a sound version.

If the answers are "you decide", use a 5-second vertical piece, one action, one silent and one sound version. If the creative direction cannot be drawn out, offer two versions to choose from. State that defaults can be overridden.

## What makes it work

- Structure (5-second baseline): Trigger → Information established → Freeze → Loop close. Trigger is one action or exposure that grabs the eye; Information established lets the key visual unfold and the title and key information land; Freeze is a fully clear frame held at least 0.5 seconds; Loop close returns to the first-frame state and connects without a flash. A 3-second version scales the same proportions, keeping the freeze at least 0.5 seconds.
- Duration stays roughly 3–5 seconds; attention drops noticeably past 10 seconds. Pause on any frame: it should still read as a finished poster.
- Hard constraints: only one action—zoom, displacement and rotation all at once looks like a template; motion starts from the center or the subject; the loop point has no skipped frames so the loop does not jump; the freeze frame is the cover's first frame, and a black first frame means the work is wasted.
- Shared writing, reference-sheet, lighting, prompt and sound rules follow [script and voice-over](../../methods/scriptsAndNarration.md), [asset design](../../methods/assetDesign.md), [light and color](../../methods/lightingAndColor.md), [prompt writing](../../methods/promptWriting.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- Titles, times, prices, logos and QR codes are always added in post and never generated because generated text is unreliable and can alter the information. Generation only makes background textures and light effects (paper grain, brushed metal, light spots), one element per piece; do not generate a "finished poster" because models mangle layout and copy.
- Treat the key visual as an asset: keep it unchanged across ratios, make the freeze frame first, and allow motion only if the still stands on its own.
- Use real cut-out product images whose colors, logo and specifications match the real product, or buyers see a different product. Time, place and prices must match the final copy exactly; write a specific date and time, not "this Saturday", and lock the copy before delivery so outdated information never ships.
- Keep one layer of light and do not let highlights eat the text. All ratios share the same background description; recompose each ratio with its own safe-area template, keeping key information clear of top and bottom interface edges because cropping or edge placement hides it.
- If the first and last states do not match, the loop flashes—use the first-frame state as the last frame or add transition frames. If text flies in from all sides while the lamp lights, cut to one action.

## Assets and reference sheets

Assets are the key visual with its publishable freeze frame first, a copy hierarchy table, one typeface, a restrained palette, logo vector if one exists, real cut-out product image for e-commerce, a safe-area template per ratio and optional separate sound effect.
