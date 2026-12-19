---
name: lighting-and-color
description: 'Unify light sources, shadows, exposure and color across references.'
metadata:
  version: "1.0.0"
  displayName: Lighting and color
  author: Openflow
---

# Lighting and color

Use when planning or checking light and color in a shot or asset set, reconciling light between references and adjacent frames, or fixing flat, muddy, wrongly colored or drifting images. Art direction and the style entity belong to `visual-style`. The SOP-facing full method, including the eight-item contract, medium table and failure table, is owned by `workflow` reference `references/methods/lightingAndColor.md`; consult it for complete tables.

## Method

1. **Keep three layers separate.** Write them in order:
   - **Base color/surface**: inherent color, texture, roughness or translucency of clothes, hair, walls, props. Belongs to asset anchors/variants; a warm lamp does not make a white shirt yellow, and a night reference's blue cast does not repaint it blue.
   - **Motivated light/material response**: where light comes from, what it hits, shadow shape/direction, exposure/contrast. A fact of the scene's space and time of day.
   - **Final color treatment**: white balance, contrast, saturation, palette proportions, grain/finish. Style entity owns the enduring treatment; each shot adds only its local color ratio.
   Never give two competing lighting or grading instructions in one shot.

2. **Find the light basis in the space and actual references.** Look for windows, doors, lamps, fire, neon, screens, sky and switch states in the location and inspected reference images; mark an inferred off-screen source as a proposal. Keep one spatial light direction per scene anchored to room landmarks, not frame sides. In a reverse shot the source stays in the same place; recalculate frame-left/right position and which half of each face is lit. An on/off light, door opening or walk into shadow is an ordered event with starting state, visible process and end state; if something must remain visible after light goes out, check an existing faint source (door gap, streetlight, window) or move the action before darkness instead of inventing a moon. A location reference owns source positions and daylight/weather facts, not shot exposure/framing; character/prop/style references do not supply their studio light. Do not claim exact kelvin, lux or contrast ratios read from an uncalibrated still; record observed direction, softness and relative warmth/color, labeling known/proposed targets.

3. **Write the viewing task before choosing means.** State what the audience must read at this instant — face, hands, cup contact, silhouette, exit, prop — not "oppressive" or "cinematic" alone. Decide the relationship of light/color to the beat: support the emotion, contrast hidden tension with ordinary brightness, stay neutral, or move into subjective feeling. Do not apply a filter per emotion or change tone with every line in one scene. Fix value first when essential information merges with background: separate subject/background by brightness/hue, adjust local contrast or shadow density, reduce background saturation only where it steals focus. Keep skin tones and recognition colors intact. End each change with a verifiable sentence ("the cup rim and both hands stay readable; the red scarf remains the one saturated accent").

4. **Write a complete lighting block for the shot.** Include all eight contract items: key source, direction and elevation, which side of the light the camera sits on, lit and shadowed sides of the subject, background brightness, exposure priority, allowed highlights, and contrast ratio. State target color temperature in kelvin with the actual source (for example 3400K tungsten, 6500K overcast window) and target contrast as a ratio (about 2:1 soft, 4:1 strong) when known or proposed; write these as target values, not measurements of an output still. Enumerate only existing highlights (wet curb, cup rim, one catchlight); "highlights everywhere" makes the image oily. Models tend to fill faces bright: for backlight or low light, state exposure priority explicitly ("expose for the bright background; the face falls into compressed deep shadow, held by silhouette and rim light"). Keep texture/grain to one line; do not stack grain, fog, glow and sharpening. For full wording templates read the workflow reference section 4.

5. **Use palette proportions drawn from the project.** Express color as proportion + real color names ("55% warm cream, 35% charcoal, 10% vermilion"), commonly 60:30:10 primary/secondary/accent, taking base relationship from the approved style entity, scene master and adopted refs. Put the accent on the one place the audience should look. Do not invent a new ratio per shot that fights asset base colors. Without a project tendency yet, choose one main relationship from the four in the workflow method and add texture sparingly; clamp caricature words by stating both ends. Match medium response: 2D uses color blocks, line and stable shadow shapes; 3D separates matte cloth from metal and uses plausible translucency; live action preserves real exposure, skin variation and highlight roll-off. Full medium table in the workflow method. Ratios/temperatures are proposed design targets, not exact observations from uncalibrated stills.

6. **Unify across references and adjacent shots.** Inspect actual references with `reference-analysis` when light/color affects a decision; viewing is separate from binding. Role exclusions: character refs give identity/base colors, not sheet neutral light; location refs give source positions/space, not shot camera/grade; prop sheets give object/base color, not product-studio light; style refs give rendering/grade, not shot light. Compare adopted results for adjacent shots, not just the plan: a pickup next to existing footage copies main direction, color temperature, shadow density and grain; continuous space/time inherits the previous segment's end state (if red emergency light was active, the next shot opens with that light/shadows while the door's base color stays unchanged). Scene changes may change light with a stated cause.

7. **Locate failures by layer.** Base color wrong → fix the asset. Light direction/shadow placement wrong → check room geometry, source position and lit surfaces. Overall grade/cast wrong → adjust style treatment or shot-local balance. Missing exposure priority/ratio → repair the lighting block. Do not redo all three layers at once. Prompt numbers are targets; only an inspected image confirms.

## Short example

Illustrative proposed lighting plan for the `episode01` cafe frame (values are proposed targets, not measurements from a still): overcast daylight through the street window at frame left, soft cool key intended around 6500K; camera on the aisle side, window lights the frame-left side of both faces and the cup, frame-right sides fall into about a 3:1 shadow. A brass pendant over the table (proposed ~2800K) adds a small warm pool on hands and cup upper edge without replacing window direction. Background counter is darker than faces. Expose for eyes and cup contact; allow window glass slight clip. Allowed highlights: one catchlight per eye, cup rim, pendant metal edge, window sill. Proposed palette: 55% warm cream/wood, 35% charcoal/dark brown, 10% vermilion scarf accent. The cream turtleneck and off-white cup keep base colors under both sources.

## Pitfalls

- "Cinematic/warm/high contrast/oppressive" without viewing task, source, direction, exposure priority and target values; omitted exposure priority filling faces flat; unlimited highlights.
- Confusing light-source kelvin, camera white balance and final grade; reporting exact kelvin/lux/ratios/measurements read from an uncalibrated still as observed facts.
- Repainting base colors for a night/colored reference, per-emotion filters, contradictory keys, or copying "left face lit" into a reverse shot.
- Copying sheet studio/neutral light into a scene, letting style override identity/shot light, inventing sources to rescue an unreadable scene, stacking grain/glow/fog, or relying on prompt values instead of viewing actual results.

## Checks

- [ ] Base color, motivated light and final grade are separate/compatible; observed direction/color and proposed targets are distinct.
- [ ] Key source exists (or is a proposal), with landmark-anchored direction/elevation; camera side, lit/shadow sides, background brightness, exposure priority, highlights and ratio are explicit.
- [ ] Color temperatures belong to named sources; palette uses proportions and real names; medium response suits the film.
- [ ] Reverse shots and continuous segments recalculate/inherit light from spatial map and end state; actual references/adopted results are compared.
- [ ] Role exclusions and style ownership hold; no sheet cast pollutes base color; failures are traced to the right layer; outputs are inspected before success claims.
