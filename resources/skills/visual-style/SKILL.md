---
name: visual-style
description: 'Define and preserve art direction across shots and assets.'
metadata:
  version: "1.0.0"
  displayName: Visual style
  author: Openflow
---

# Visual style

Use when defining or updating the project's art direction/style entity, choosing which style guidance an image or shot needs, or checking why assets and shots look like different films. This skill owns the enduring look; `lighting-and-color` owns a shot/scene's light, shadows, exposure and colour. The full style-determination, confirmation and freezing procedure is owned by `workflow` reference `references/globalStyle.md`; use it for production sign-off.

## Principles

- **Read pointers into fixed axis values.** A word, image, director or reference is a pointer, not a style. Choose the axes that matter — medium and craft, realism/stylization, shape and line, body proportions, palette system, material/texture rendering, finish/edge treatment, composition habits, period feel, tone, boundary and camera-language habits (viewing angle/shot-size only, not in-shot movement) — and write one observable value per axis. The text must still make sense after the pointer is removed.
- **Write positively in the content language.** Use one project language and state the desired look positively rather than listing what to avoid; negatives pull unwanted concepts into every asset. Keep story characters, locations, props, dialogue, plot, in-shot camera moves and a shot's light setup out of style text. Palette may be fixed as proportion plus real colour names; proportions and head counts are proposed design targets, not measurements read from uncalibrated stills. A scene may change lighting state without repainting base colours.
- **Separate style from shot light and content.** Style decides how images are rendered and what the film consistently looks like: enduring rendering tendencies and a palette system. It does not decide a shot's key light source, elevation, shadows, exposure priority, allowed highlights or time-of-day cast — those are physical facts set by `lighting-and-color` and the location's real sources. A style reference owns texture, line, tone, grain and grading treatment, not identity, gear, blocking, action, optics or light direction. For night or unusual light, keep the style treatment and change lighting facts rather than restyling the film for one scene.
- **Freeze one Library style entity and reference it everywhere.** Use a user `@template` if supplied; otherwise load `style/art-direction` via `read_template`. Once approved, save the text as a Library style entity under `entities/<style-id>.xml` following `protocol/entity`, with one axis per line so images can select axes; for frequent subsets create a named style variant instead of editing per shot. Reference it as `@{<style-id>}` or `@{<style-id>/<variant>}`, never paste style paragraphs or scatter rules into notes. Confirm authorization before computing a style confirmation image; revise the text and regenerate that one image rather than rolling variants. The user adopts results; never auto-adopt or write unrelated files.
- **Apply selectively and consistently.** Choose relevant axes by image type using `workflow` reference `references/methods/formatRules/assets.md`; do not paste the whole block into a prop sheet needing no lighting axis. Assets carry the fixed look into shots through references. In shots preserve medium, line, proportions, palette relationships, material response and finish; change only framing, action, light and scene-specific colour ratios. If something drifts, compare against the style axis lines: fill an empty axis or remove a contradictory value instead of adding synonyms. Fix identity or blocking at its own layer.

## Pitfalls

Style pointers like "cinematic" or "premium" instead of observable values; conflicting values or synonyms on one axis; negative lines retrieving the rejected look; proposed ratios or head counts treated as observed measurements; story content, dialogue, in-shot camera movement or shot light leaking into art direction; pasting style text instead of referencing the frozen entity/variant; editing style per shot for local light; letting a style reference override identity, blocking or shot light; judging style from metadata without viewing results; auto-adopting or rewriting files without approval.
