---
name: lighting-and-color
description: 'Unify light sources, shadows, exposure and color across references.'
metadata:
  version: "1.0.0"
  displayName: Lighting and color
  author: Openflow
---

# Lighting and color

Use when planning or checking light and color in a shot or asset set, reconciling light between references and adjacent frames, or fixing flat, muddy, wrongly colored or drifting images. Art direction and the style entity belong to `visual-style`. The SOP-facing full method, including the detailed eight-item contract, medium table and failure table, is owned by the `workflow` reference `references/methods/lightingAndColor.md`; consult it for those complete tables.

## Method

1. **Keep three layers separate.** Write them in this order:
   - **Base color and surface**: inherent color, texture, roughness or translucency of clothes, hair, walls and props. It belongs to asset anchors and variants; a warm lamp does not make a white shirt yellow, and a night reference's blue cast does not repaint it blue.
   - **Motivated light and material response**: where light comes from, what it hits, shadow shape/direction, exposure and contrast. This is a fact of the scene's space and time of day.
   - **Final color treatment**: white balance, contrast, saturation, palette proportions, grain and finish. The style entity owns the enduring treatment; each shot adds only its local color ratio.
   Never give two competing lighting or grading instructions in one shot.

2. **Find the light basis in the space and actual references.** Look for windows, doors, lamps, fire, neon, screens, sky and switch states in the location and inspected reference images; if an off-screen source must be inferred, mark it as a proposal. Keep one spatial light direction per scene, anchored to room landmarks rather than frame sides. In a reverse shot the source stays in the same place in the room, so its frame-left/right position and which half of each face is lit are recalculated. An on/off light, door opening or walk into shadow is an ordered event with a starting state, visible process and end state; if something must remain visible after a light goes out, check for an existing faint source (door gap, streetlight, window) or move the action before darkness instead of inventing a moon. A location reference owns source positions and daylight/weather facts, not the shot's exposure or framing; a character, prop or style reference does not supply its studio light.

3. **Write the viewing task before choosing means.** State what the audience must read at this instant — a face, hands, the cup contact, a silhouette, an exit, a prop — rather than "oppressive" or "cinematic" alone. Decide the relationship of light/color to the beat: support the emotion, contrast hidden tension with ordinary brightness, stay neutral, or move into subjective feeling. Do not apply a filter per emotion or change the color tone with every line in one scene. Fix value first when essential information merges with the background: separate subject and background by brightness/hue, adjust local contrast or shadow density, and reduce background saturation only where it steals focus. Keep skin tones and recognition colors intact. End each change with a sentence a viewer can verify ("the cup rim and both hands stay readable; the red scarf remains the one saturated accent").

4. **Write a complete lighting block for the shot.** Include all eight contract items: key source, direction and elevation, which side of the light the camera sits on, lit and shadowed sides of the subject, background brightness, exposure priority, allowed highlights, and contrast ratio. State color temperature in kelvin with the actual source (for example 3400K tungsten, 6500K overcast window), and write contrast as a ratio (about 2:1 soft, 4:1 strong). Enumerate only existing highlights (wet curb, cup rim, one catchlight); "highlights everywhere" makes the whole image oily. Models tend to fill faces bright: for backlight or low light, state the exposure priority explicitly ("expose for the bright background; the face falls into compressed deep shadow, held by silhouette and rim light"). Keep texture/grain to one line; do not stack grain, fog, glow and sharpening. For the full wording templates read the workflow reference section 4.

5. **Use palette proportions drawn from the project.** Express color as proportion + real color names ("55% warm cream, 35% charcoal, 10% vermilion"), commonly 60:30:10 primary/secondary/accent, taking the base relationship from the approved style entity, scene master and adopted reference images. Put the accent on the one place the audience should look. Do not invent a new ratio per shot that fights the asset base colors. If the project has no tendency yet, choose one main relationship from the four in the workflow method and add texture sparingly; clamp caricature words by stating both ends. Match the medium's response: 2D stays with color blocks, line and stable shadow shapes; 3D separates matte cloth from metal and uses translucency only where plausible; live action preserves real exposure, skin variation and highlight roll-off. The full medium table is in the workflow method.

6. **Unify across references and adjacent shots.** Inspect actual references with `reference-analysis` when their light or color affects a decision; viewing is separate from binding. Use the role exclusions: character references give identity/base colors, not their sheet's neutral light; location references give source positions/space, not the shot's camera or grade; prop sheets give object/base color, not product-studio light; style references give rendering/grade, not shot light. For adjacent shots compare adopted results, not just the plan: a pickup next to existing footage copies its main direction, color temperature, shadow density and grain; a continuous space/time inherits the state at the end of the previous segment (if red emergency light was active, the next shot opens with that light and its shadows, while the door's base color stays unchanged). Scene changes may change the light with a stated cause.

7. **Locate failures by layer.** Base color wrong → fix the asset. Light direction or shadow placement wrong → check room geometry, source position and lit surfaces. Overall grade/cast wrong → adjust the style treatment or shot-local balance. Missing exposure priority or ratio → repair the lighting block. Do not redo all three layers at once. Remember prompt numbers are targets; only an inspected image can confirm the result.

## Short example

Illustrative `episode01` cafe frame: overcast daylight through the street window at frame left, about 6500K, large soft key; the camera is on the aisle side with the window lighting the frame-left side of both faces and the cup, frame-right sides falling into about a 3:1 shadow. A brass pendant over the table, about 2800K, adds a small warm pool on the hands and the cup's upper edge; it does not replace the window direction. Background counter is one stop darker than the faces. Expose for the eyes and cup contact and allow the window glass to clip slightly; allowed highlights are one catchlight per eye, the cup rim, the pendant metal edge and the window sill. Palette: 55% warm cream and wood, 35% charcoal and dark brown, 10% vermilion scarf accent. The cream turtleneck and off-white cup keep their base colors under both sources.

## Pitfalls

- Writing "cinematic", "warm", "high contrast" or "oppressive" without a viewing task, source, direction, exposure priority and numbers.
- Leaving out exposure priority so faces fill flat under backlight; or naming highlights without limiting them.
- Confusing light-source kelvin, camera white balance and final warm/cool grade as if one derives from the others.
- Changing clothing or prop base colors to match a night/colored reference, or relighting every shot with a different mood filter.
- Giving one scene two contradictory key directions, or copying "left face lit" mechanically into a reverse shot.
- Copying studio/softbox light from a character or prop sheet into a scene; making a style reference override identity or shot light.
- Stacking grain, glow, fog and sharpening; relying on prompt values as proof the result met them.
- Copying the sheet's neutral light into a location or inventing a new light source to rescue an unreadable scene.

## Checks

- [ ] Base color, motivated light and final grade are separated and compatible.
- [ ] Key source exists in the space (or is marked proposal), with direction/elevation anchored to landmarks.
- [ ] Camera side, lit/shadow sides, background brightness, exposure priority, allowed highlights and ratio are explicit.
- [ ] Color temperatures belong to named sources; palette uses proportions and real color names.
- [ ] Reverse shots and continuous segments recalculate or inherit light from the spatial map and end state.
- [ ] Reference roles and style ownership are respected; no sheet light or cast pollutes base color.
- [ ] Medium response is appropriate; failure is traced to the right layer; actual output is inspected before claiming success.
