# Determining the style

**Style is not a word; it is a set of values on axes.** Selecting the style turns the pointer the user gives—word, title, image, adjective, or feeling—into one point, writes one fixed set of axis lines, and freezes it.

## 1. Model: style is an axis space

Every picture sits on fourteen axes: Medium and craft / Period feel / Shape and line / Realism / Palette / Light and shadow / Material and texture / Body proportions / Space and composition / Information density / Camera language / Tone / Finish / Boundary. Stored text writes one axis per line; an asset image prompt takes only the lines its type needs (`references/methods/formatRules/assets.md`). The **boundary** axis governs which side the style drifts to; state what that side looks like because the line is copied verbatim into asset prompts. **Camera language** records only viewing-angle and shot-size habits, never in-shot movement; movement obeys model rules per prompt.


## 2. Three invariants

- **Single-value rule.** Each axis lands on one value; "seven or eight heads tall" becomes "7 heads tall".
- **Observability rule.** Every value must be verifiable in the picture and stated positively. "Cinematic restraint", "Chinese-animation feel", and "no 3D" fail; write where light comes from, how many colors are in the palette, how faces are drawn, what the surface is like.
- **Remove-the-pointer rule.** The final text must still hold after the pointer is removed; otherwise it described the pointer, not a value.

## 3. The four translation steps

1. **Read** the pointer, reading off as many axes as possible (image > title > word > adjective).
2. **Fill gaps** with the most conservative executable value by judgment or ask (section 4).
3. **Converge** pointer, read, and filled values into one point; check they hold together.
4. **Remove the pointer**—word, title, image, director's name—and reread; if it holds, translation is complete.

## 4. What to ask

Ask only about an axis where a wrong answer makes another film, not another detail: "who is it for" must be asked; "third palette color ochre or brick red" is detail. Realistic vs non-realistic almost always makes another film; if unspecified, offer one of each before the style is set. Asking rhythm follows `references/responseStyle.md`.

If the same axis is still "whatever" after two asks: detail axis → most conservative feasible value, explain it and allow overrule; film-making axis → write two text versions, describe each in one sentence, let them pick one, then produce the confirmation image. Never ask a third time.

## 5. Two failures, two cures

A style fails by **wobble** (same block, different results—stability failure) or **wrong** (runs agree but not with intent—fidelity failure). Wobble means an empty axis → fill it, or two values on one axis → delete one (section 2). Hue or grain drift is a missing item; realistic vs cartoon is a conflict; cure conflict by subtraction.

## 6. Conflict and fusion

**Conflict** is two values on one axis: pick one by default; if truly irreconcilable, fall back to two complete versions to pick from, not a forced hybrid. **Fusion** assigns a source to each different axis, sets the main axis and proportions as observable sentences (neon at half vs neon only on the sign), and records the assignment with the style text and version.

## 7. What it looks like when written

Once "Disney" is translated, it looks like this. Each line starts with its exact axis name from section 1; each item is one positive value with no pointer. Omitted here: Tone, Period feel, Realism, Information density; add per film. Write in the project content language with no model, platform, or source names; a Chinese-language project uses Chinese instead. Model syntax follows the selected format.

```
Medium and craft: Hand-drawn 2D cel animation, flat colors.
Shape and line: Closed black outlines, even weight, rounded corners.
Palette: Warm amber and cream base (70%), teal accent (5%), light even skin tones.
Light and shadow: Single key light from upper back left at 45 degrees; soft gradients to mid-gray, warm rim light.
Material and texture: Soft watercolor background, two depth layers; flat skin and clothing.
Body proportions: 6.5 heads tall; eyes one third of face, two highlights per iris, small nose, simplified limbs, expression range twice real life; upright animal characters with human hands.
Space and composition: Flat theatrical staging; sharp foreground, hazy background.
Camera language: Eye-level, frontal, human eye height, mostly medium and close shots.
Finish: Clean single line, flat blocks, tidy edges.
Boundary: Always flat 2D drawing; simplified cartoon features, saturated bright colors, smooth brushstrokes, gentle contrast.
```

Passes section 2: no Disney, "classic", or "premium"; "no 3D, no low saturation" became "always flat 2D drawing" and "saturated bright colors". For 3D, replace the whole text.

## 8. Verification

Before each style image or rerun, follow generation authorization in `references/methods/canvasAndDelivery.md` section 3; text-only confirmation skips the image.

**One confirmation image.** After text is final, produce only one image with same text and subject; each revision changes only text. If unsatisfied, change text and regenerate this image—never several choices or a different reference image. If approved, freeze; if they point out a problem, ask for one thing wrong, change one sentence, regenerate.

## 9. Freezing

Once final, each line is a constant for the whole film: save it as the Library style entity's description (section 10) and reference it from prompts per `references/methods/formatRules/assets.md`. Synonyms make constraints drift; freezing guards drift, not single value (section 2). Use one language only; pasting two versions rewrites every shot.

## 10. Landing it: save the style in the Library

Save the final text as a global Library style entity under `entities/<style-id>.xml` with `kind="style"` (read skill `protocol/entity` first); it appears in the reference rail when used. Never store style text in `AGENTS.md` or a canvas note.

- Default `<desc>`: one axis per line prefixed by name, used axes only, style values only (no story, dialogue, or notes).
- Reference it as `@{<style-id>}` (`#desc` for text only), or a variant (`id="sheet"`/`id="scene"`) for selected axes as `@{<style-id>/<variant>}`; never paste style text.
- The confirmation image is evidence, not the carrier: if kept, save it into an entity variant (Save to entity/Save as new variant), which copies to `media/imports/` and binds as style reference.
- Disk text matches the approved text character for character: show revisions first; read `<desc>` back after writing.
- No-image film: record text-card, subtitle, and packaging style (typeface, size, color, position), no confirmation image. Live-action with inserts: write from existing footage (light, color, grain, lens); compare side by side.
- Keep the rest of `AGENTS.md`, record the entity ID under `## Style`, and change only the entity when style changes. It is the single source: asset prompts reference it or its variant; video prompts inherit style via reference images, unless a video has none and references the entity.
- It says how to draw, not what to draw: materials generally ("metal with rust and scratches"); weather, location types, specific objects belong in scenes/prompts. Confirm positive, single-valued, observable, pointer-free text with no film-specific objects.

In the same round verify as in `references/methods/canvasAndDelivery.md` section 6.
