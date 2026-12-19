---
name: visual-style
description: 'Define and preserve art direction across shots and assets.'
metadata:
  version: "1.0.0"
  displayName: Visual style
  author: Openflow
---

# Visual style

Use when defining or updating the project's art direction/style entity, choosing which style guidance an image or shot needs, or checking why assets and shots look like different films. This skill owns the enduring look; `lighting-and-color` owns the light, shadows, exposure and color of a particular shot or scene. The full style-determination, confirmation and freezing procedure is owned by the `workflow` reference `references/globalStyle.md`; use it for production sign-off.

## Method

1. **Translate pointers into fixed axis values.** A word, image, director or reference is a pointer, not a style. Read it into single-valued, observable lines across the axes that matter to this project: medium and craft, degree of realism/stylization, shape and line, body proportions, palette system, material and texture rendering, finish and edge treatment, space/composition habits, information density, period feel, tone, boundary, and camera language habits (typical viewing angle/shot size only, not in-shot movement). Each axis gets one value; write what is visible, not words like "premium", "cinematic feel" or "Chinese-animation feel". The finished text must still make sense after the original pointer is removed. For example, replace "premium 3D" with "stylized 3D, smooth bevelled forms, matte cloth and worn leather, cool grey base with one warm accent".

2. **Write positively and in the content language.** Use one project language. State the desired state positively ("always flat 2D cel drawing; ink contours of even weight; matte paper grain") rather than "no 3D" or "not low saturation"; negative lines pull the unwanted concept into every asset. Do not put story characters, locations, props, dialogue, plot, in-shot camera moves or a shot's light setup into the style text. Palette may be fixed as a proportion + real colour names ("about 60% warm cream, 30% charcoal ink, 10% vermilion accent"); a particular scene may change its lighting state without repainting those base colours.

3. **Separate style from shot light and content.** Style decides *how* the image is rendered and what the film consistently looks like. It may set an enduring rendering tendency ("flat color blocks with hard-edged shadows", "soft matte surfaces", "restrained natural grade") and a palette system. It does not decide where a shot's key light comes from, its elevation, shadows, exposure priority, allowed highlights or time-of-day cast — those are physical facts of the shot, set by `lighting-and-color` and the location's real sources. A style reference owns texture, line, tone, grain and grading treatment, not a character's identity, gear, blocking, action, optics or light direction. When a shot needs night, a practical lamp or a different emotional light, keep the style treatment and change the lighting facts; do not restyle the whole film for one scene.

4. **Freeze one Library style entity and reference it everywhere.** Use a user `@template` if supplied; otherwise load the `style/art-direction` default template with `read_template`. Once approved, save the text as a Library `entities/<style-id>.xml` style entity following `protocol/entity`, keeping one axis per line so images can select the axes they need; if a subset is needed often, create a named style variant instead of editing the text per shot. Reference the style entity in prompts as `@{<style-id>}` (or `@{<style-id>/<variant>}`), never paste the style paragraphs or scatter style rules into notes. Confirm authorization before spending compute on a style confirmation image; revise the text and regenerate that one confirmation image rather than rolling variants.

5. **Apply selectively and consistently.** Choose the relevant axes for the image type using the `workflow` reference `references/methods/formatRules/assets.md`; do not paste the whole block into a prop sheet that needs no lighting axis. Asset images carry the fixed look into shots through their reference images. In shots, preserve medium, line, proportions, palette relationships, material response and finish; change only the current shot's framing, action, light and scene-specific color ratios. If an asset or shot drifts, first compare it against the style axis lines: fill an empty axis or remove a contradictory value instead of adding synonyms. If identity or blocking is wrong, fix that layer, not the style.

## Short example

Illustrative style entity for `episode01`:

```text
Medium and craft: hand-drawn 2D animation with cel shading and ink contours.
Shape and line: closed dark-brown outlines of even weight; rounded corners.
Body proportions: 6.5 heads tall; eyes one-third of face height; simplified hands with five visible fingers.
Palette: about 65% warm paper cream, 25% slate ink, 10% vermilion accent.
Light and shadow: hard-edged two-tone shadow blocks; cool grey shadow color; highlights as solid light blocks.
Material and texture: flat color fills with dry-brush edge texture and light paper grain.
Boundary: always flat two-dimensional drawing; matte surfaces; quiet edge detail.
```

The style stays the same in a night cafe shot; the shot prompt changes the window/lamp source, exposure and local ratios, not the line, proportions or palette system.

## Pitfalls

- Writing a style word or pointer ("cinematic", "premium", a film title) instead of observable values.
- Two values on one axis ("seven or eight heads tall"), conflicting lines, or unresolved synonyms.
- Negative style lines ("no 3D", "not blurry") that retrieve the rejected look.
- Story-specific characters, locations, props or dialogue leaking into art direction.
- Mixing in-shot camera movement or a specific shot's light direction/exposure into the style entity.
- Pasting style text into prompts instead of referencing the style entity/variant, or editing style text per shot to fix local light.
- Using a style reference to override identity, blocking or shot light; or judging style from metadata instead of actual results.

## Checks

- [ ] Every axis used is single-valued, observable, positive and free of pointers.
- [ ] Style text contains rendering/palette/medium rules, not story content, camera moves or shot-specific lighting.
- [ ] Style vs light ownership is clear: shot light is motivated and belongs to the current scene.
- [ ] One frozen Library style entity (or named variant) is referenced, not pasted or scattered.
- [ ] User template or default style template was followed; compute approval was obtained before a confirmation image.
- [ ] Assets and shots preserve the same style axes while their local light, scene and action legitimately differ.
