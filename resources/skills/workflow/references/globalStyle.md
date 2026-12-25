# Determining the style

**Style is not a word; it is a set of values on axes.** Selecting the style turns the pointer the user gives—word, title, image, adjective, or feeling—into one point, writes it as a short cue plus an art bible, and freezes both.

## 1. Model: style is an axis space

Four axes are required and one is conditional. They do not overlap, so each visible trait has exactly one home. Write one axis per line.

| Axis | Records | Leaves out |
|---|---|---|
| **Medium and realism** | The film's one medium or craft, and how realistic or stylized it is | Several candidate media |
| **Palette** | Main, secondary and accent colors with proportion and saturation | Colors of one scene or costume |
| **Material and texture** | How surfaces respond, wear, grain or brushwork | Specific objects |
| **Lighting contrast** | How strong the light-dark contrast is, how hard or soft its edges are | Light direction, time of day and weather, which belong to the location and the shot |
| **Shape and line** (non-realistic projects only) | Outline, line quality, head-to-body and feature proportions | Delete the line for a realistic project |

One optional **Boundary** line states in positive words which side the style stays on when it drifts. Composition, camera habits, period objects and mood are not style axes: they belong to the storyboard, the scene and the shot, and a style line about them fights every prompt that sets them.

**Two layers in one style entity.** Long style text in every prompt competes with the subject and dilutes identity, so prompts carry only a short cue and the full text stays out of them:

| Variant | Content | Used for |
|---|---|---|
| `default` | One concise sentence (at most about 40 Chinese characters, or about 25 English words) plus the approved style confirmation image | What `@{<style-id>}` expands and binds in asset and scene prompts |
| `bible` | The axis lines above, no media | User sign-off, drift diagnosis, and generating the confirmation image through `@{<style-id>/bible#desc}` |

## 2. Four invariants

- **Single-value rule.** Each axis lands on one value; "seven or eight heads tall" becomes "7 heads tall".
- **Observability rule.** Every value must be verifiable in the picture and stated positively. "Cinematic restraint", "Chinese-animation feel", and "no 3D" fail; write how deep the shadows go, how many colors are in the palette, how faces are drawn, what the surface is like.
- **Remove-the-pointer rule.** The final text must still hold after the pointer is removed; otherwise it described the pointer, not a value.
- **Identifiability rule.** A medium or craft phrase is allowed when anyone could sort pictures by it: `写实电影画风`, `live-action film look`, `35mm film`, `2D cel animation`, `ink wash`. Use it in the cue with one or two concrete visible traits, such as a muted teal-gray palette or fine grain. Words that only praise stay out everywhere—`高级感`, `大片质感`, `电影级`, `唯美`, `克制`, `cinematic`, `premium`—because no picture proves them and the model fills them with its own default look.

## 3. The four translation steps

1. **Read** the pointer, reading off as many axes as possible (image > title > word > adjective).
2. **Fill gaps** with the most conservative executable value by judgment or ask (section 4).
3. **Converge** pointer, read, and filled values into one point; check they hold together.
4. **Remove the pointer**—word, title, image, director's name—and reread; if it holds, translation is complete.

## 4. What to ask

Ask only about an axis where a wrong answer makes another film, not another detail: "who is it for" must be asked; "third palette color ochre or brick red" is detail. Realistic vs non-realistic almost always makes another film; if unspecified, offer one of each before the style is set. Asking rhythm follows `references/responseStyle.md`.

If the same axis is still "whatever" after two asks: detail axis → most conservative feasible value, explain it and allow overrule; film-making axis → write two text versions, describe each in one sentence, let them pick one, then produce the confirmation image. Never ask a third time.

## 5. Two failures, two cures

A style fails by **wobble** (same block, different results—stability failure) or **wrong** (runs agree but not with intent—fidelity failure). Diagnose against the `bible` lines, then change the cue only if it lacks or contradicts the drifting trait. Wobble means an empty axis → fill it, or two values on one axis → delete one (section 2). Hue or grain drift is a missing item; realistic vs cartoon is a conflict; cure conflict by subtraction.

## 6. Conflict and fusion

**Conflict** is two values on one axis: pick one by default; if truly irreconcilable, fall back to two complete versions to pick from, not a forced hybrid. **Fusion** assigns a source to each different axis, sets the main axis and proportions as observable sentences (neon at half vs neon only on the sign), and records the assignment with the style text and version.

## 7. What it looks like when written

Once "Disney" is translated, it looks like this. Each bible line starts with its exact axis name from section 1; each item is one positive value with no pointer. Write in the project content language with no model, platform, or source names; a Chinese-language project uses Chinese instead.

`default`, the short cue:

```
2D cel animation, warm amber and cream palette, clean closed outlines.
```

`bible`, the axis lines:

```
Medium and realism: Hand-drawn 2D cel animation, clearly stylized, expressions twice as large as in real life.
Palette: Saturated warm amber and cream base (70%), soft brown secondary (25%), teal accent (5%), light even skin tones.
Material and texture: Flat color on skin and clothing, soft watercolor texture on backgrounds, smooth brushstrokes.
Lighting contrast: Gentle contrast, shadows stop at mid-gray, soft shadow edges.
Shape and line: Closed black outlines of even weight, rounded corners; 6.5 heads tall, eyes one third of the face, small nose, simplified limbs.
Boundary: Always flat 2D drawing with saturated bright colors.
```

Passes section 2: no Disney, "classic", or "premium"; "no 3D, no low saturation" became "always flat 2D drawing" and "saturated bright colors". The cue repeats bible values and adds none of its own. For 3D, replace both texts.

## 8. Verification

Before each style image or rerun, follow generation authorization in `references/methods/canvasAndDelivery.md` section 3; text-only confirmation skips the image.

**One confirmation image.** After text is final, produce only one image. Its prompt references `@{<style-id>/bible#desc}`, so the picture tests the full text, plus one plain subject; each revision keeps the subject and changes only the bible text. If unsatisfied, change text and regenerate this image—never several choices or a different reference image. If they point out a problem, ask for one thing wrong, change one sentence, regenerate. If approved, bring the cue in line with the final bible, save the image into the `default` variant, and freeze.

## 9. Freezing

Once final, the cue and every bible line are constants for the whole film: save them in the Library style entity (section 10) and reference them from prompts per `references/methods/formatRules/assets.md`. Synonyms make constraints drift; freezing guards drift, not single value (section 2). Use one language only; pasting two versions rewrites every shot.

## 10. Landing it: save the style in the Library

Save the final text as a global Library style entity under `entities/<style-id>.xml` with `kind="style"` (read skill `protocol/entity` first); it appears in the reference rail when used. Never store style text in `AGENTS.md` or a canvas note.

```xml
<entity id="film-style" kind="style" name="Film style">
  <variant id="default" name="Default">
    <desc>2D cel animation, warm amber and cream palette, clean closed outlines.</desc>
    <media id="style-image" src="media/imports/film-style.png" />
  </variant>
  <variant id="bible" name="Art bible">
    <desc>Medium and realism: Hand-drawn 2D cel animation, clearly stylized.
Palette: Saturated warm amber and cream base (70%), teal accent (5%).
Material and texture: Flat color on skin and clothing, watercolor backgrounds.
Lighting contrast: Gentle contrast, shadows stop at mid-gray, soft edges.
Shape and line: Closed black outlines of even weight; 6.5 heads tall.</desc>
  </variant>
</entity>
```

- Name the second variant `Art bible`, or `美术细则` in a Chinese-language project. Both descriptions hold style values only (no story, dialogue, or notes).
- Prompts reference `@{<style-id>}`; only the confirmation image references `@{<style-id>/bible#desc}`. Never paste style text.
- The user adds the approved confirmation image to `default` with Save to entity, which copies it to `media/imports/`; from then on `@{<style-id>}` also binds it. Leave `bible` without media.
- **Older style entity with a long `default`:** propose the split, show both texts, and after approval move the axis lines to `bible` and leave the cue and the image in `default`. The user can also do it with `Split into short cue & bible` in the Inspector.
- Disk text matches the approved text character for character: show revisions first; read both `<desc>` back after writing.
- No-image film: record text-card, subtitle, and packaging style (typeface, size, color, position), no confirmation image. Live-action with inserts: write from existing footage (contrast, color, grain); compare side by side.
- Keep the rest of `AGENTS.md`, record the entity ID under `## Style`, and change only the entity when style changes. It is the single source: asset prompts reference it; video prompts inherit style via reference images, unless a video has none and references the entity.
- It says how to draw, not what to draw: materials generally ("metal with rust and scratches"); weather, location types, specific objects belong in scenes/prompts. Confirm positive, single-valued, observable, pointer-free text with no film-specific objects.

In the same round verify as in `references/methods/canvasAndDelivery.md` section 6.
