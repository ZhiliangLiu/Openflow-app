---
name: visual-style
description: 'Define and preserve art direction across shots and assets.'
metadata:
  version: "1.0.0"
  displayName: Visual style
  author: Openflow
---

# Visual style

Use when defining or updating the project's art direction/style entity, choosing which style guidance an image or shot needs, or checking why assets and shots look like different films. This skill owns the enduring look; `lighting-and-color` owns a shot/scene's light, shadows, exposure and color. The full style-determination, confirmation and freezing procedure is owned by the `workflow` reference `references/globalStyle.md`; use it for production sign-off.

## Method

1. **Translate pointers into fixed axis values.** A word, image, director or reference is a pointer, not a style. Read it into single-valued, observable lines across the axes that matter: medium and craft, realism/stylization, shape and line, body proportions, palette system, material/texture rendering, finish/edge treatment, space/composition habits, information density, period feel, tone, boundary, and camera language habits (typical viewing angle/shot size only, not in-shot movement). One value per axis; write visible things, not "premium", "cinematic feel" or "Chinese-animation feel". The text must still make sense after the pointer is removed. For example, replace "premium 3D" with "stylized 3D, smooth bevelled forms, matte cloth and worn leather, cool grey base with one warm accent".

2. **Write positively and in the content language.** Use one project language. State the desired state positively ("always flat 2D cel drawing; ink contours of even weight; matte paper grain") rather than "no 3D" or "not low saturation"; negative lines pull the unwanted concept into every asset. Do not put story characters, locations, props, dialogue, plot, in-shot camera moves or a shot's light setup into style text. Palette may be fixed as proportion + real colour names ("about 60% warm cream, 30% charcoal ink, 10% vermilion accent"); a scene may change its lighting state without repainting those base colours. Proportions, palette percentages and head counts are proposed design targets, not measurements read from uncalibrated stills.

3. **Separate style from shot light and content.** Style decides *how* images are rendered and what the film consistently looks like: enduring rendering tendencies ("flat color blocks with hard-edged shadows", "soft matte surfaces", "restrained natural grade") and a palette system. It does not decide a shot's key light source, elevation, shadows, exposure priority, allowed highlights or time-of-day cast — those are physical facts set by `lighting-and-color` and the location's real sources. A style reference owns texture, line, tone, grain and grading treatment, not identity, gear, blocking, action, optics or light direction. For night, a practical lamp or different emotional light, keep the style treatment and change the lighting facts; do not restyle the whole film for one scene.

4. **Freeze one Library style entity and reference it everywhere.** Use a user `@template` if supplied; otherwise load `style/art-direction` via `read_template`. Once approved, save the text as a Library `entities/<style-id>.xml` style entity following `protocol/entity`, one axis per line so images can select axes; for frequent subsets create a named style variant instead of editing per shot. Reference it as `@{<style-id>}` (or `@{<style-id>/<variant>}`), never paste style paragraphs or scatter rules into notes. Confirm authorization before compute on a style confirmation image; revise the text and regenerate that one confirmation image rather than rolling variants. The user adopts results; never auto-adopt or write unrelated files.

5. **Apply selectively and consistently.** Choose relevant axes by image type using `workflow` reference `references/methods/formatRules/assets.md`; do not paste the whole block into a prop sheet needing no lighting axis. Assets carry the fixed look into shots through references. In shots preserve medium, line, proportions, palette relationships, material response and finish; change only framing, action, light and scene-specific color ratios. If something drifts, compare against the style axis lines: fill an empty axis or remove a contradictory value instead of adding synonyms. If identity or blocking is wrong, fix that layer.

## Short example

Illustrative proposed `episode01` style entity (design targets, not measurements from stills):

```text
Medium and craft: hand-drawn 2D animation with cel shading and ink contours.
Shape and line: closed dark-brown outlines of even weight; rounded corners.
Body proportions: about 6.5 heads tall; eyes one-third of face height; simplified hands with five visible fingers.
Palette: about 65% warm paper cream, 25% slate ink, 10% vermilion accent.
Light and shadow: hard-edged two-tone shadow blocks; cool grey shadow color; highlights as solid light blocks.
Material and texture: flat color fills with dry-brush edge texture and light paper grain.
Boundary: always flat two-dimensional drawing; matte surfaces; quiet edge detail.
```

A night cafe shot keeps the style: the shot prompt changes window/lamp source, exposure and local ratios, not line, proportions or palette system.

## Pitfalls

- Style pointers ("cinematic", "premium", a film title) instead of observable values; two conflicting values/synonyms on one axis; negative lines retrieving the rejected look; proposed ratios/head counts treated as observed measurements.
- Story characters/locations/props/dialogue leaking into art direction, or in-shot camera movement/shot light direction/exposure mixing in.
- Pasting style text instead of referencing the frozen entity/variant; editing style per shot for local light; letting a style reference override identity, blocking or shot light.
- Judging style from metadata without viewing results; auto-adopting or rewriting files without user approval.

## Checks

- [ ] Axes are single-valued, observable, positive and pointer-free; proposed targets are labeled.
- [ ] Style text holds rendering/palette/medium rules with no story content, camera moves or shot-specific lighting.
- [ ] Style vs light ownership is clear; one frozen style entity/variant is referenced, not pasted or scattered.
- [ ] Template, compute approval and user adoption are respected; assets and shots preserve style axes while local light, scene and action differ.
