# Light and color

The light-and-color workflow method shared by assets and shots: where light comes from, how it lands within the art style, and how to avoid jumps across shots.

The art style text frozen in the Library style entity (`entities/<style-id>.xml`) governs "what this film looks like"; this method governs "how this shot's light and color land within the art style" and does not change it. Shot lighting craft, medium control targets, base light/color relationships, and the failure catalog belong to skill `shot-craft`; inspecting actual images and diagnosing defects belong to skill `visual-review`; the style entity and enduring treatment follow `references/globalStyle.md` and skill `asset-design`. These pointers are conditional.

## 1. Separate three layers: base color, lit response, grading

| Layer | What it determines | Where to write it |
| --- | --- | --- |
| Asset base color and surface | Inherent color, texture, roughness, or translucency of clothing, hair, walls, and props | Asset anchors and preservation items |
| Ambient light and material response | Where light comes from, what it illuminates, the light/dark relationship, how the same surface reflects or transmits light | Scene state, the shot's space and lighting |
| Final color treatment | White balance, overall color cast, relationship of value and saturation, contrast, texture | Art style text in asset images (carried into video by reference images) + the shot's style block |

Define base color first, then read the time of day and real light sources, and only then decide overall color: a white shirt looks warm under a warm lamp but stays white in the asset. Post-production grading cannot conjure a window or change a light switch; real lighting changes do not dye clothing and skin one color. Within one shot the three layers combine into one compatible description.

## 2. Write the viewing task first, then choose the means

"Cinematic", "oppressive", and "warm" are directions; rewrite them as viewing tasks ("first see her clench the envelope, then realize someone is behind the door"). Plot facts (time, weather, a light switch, recognition colors, space) must not be rewritten by style words. Choose the light/color relationship to the beat—support it, contrast hidden turbulence with ordinary brightness, stay neutral, or enter subjective feeling—without a filter per emotion. Close with one verifiable sentence ("the edges of tools in the dark are discernible; the warm bright area on the cabinet is preserved; red packaging is less prominent"). Confirm grain, midtone thickness, or softening will not cover action, on-screen text, or material differences. Craft checklists and base relationships are in skill `shot-craft`.

## 3. Six steps for using light

The craft sequence (light basis in space, viewing focus, value, hard/soft edges, spatial consistency, action range—light changes, door opening, occlusion, turning off a light have order and end states) is owned by skill `shot-craft`. Here, tie light to real sources, predetermine the light basis in scene state, and avoid conjuring windows or moons to rescue a shot.

## 4. The lighting contract: eight items in the prompt

Write all eight in the video prompt's lighting block: key light source; direction and elevation; camera side; subject's lit and shadowed sides; background brightness; exposure priority; allowed highlights; lighting ratio. The list is also a required Seedance block in `references/methods/formatRules/seedance.md`. Write light/dark as target ratios and color temperature per named source; "high contrast" or "dusk, backlit, very warm" alone writes nothing. Write failures as positive states, keep one spatial light direction per scene, and recalculate frame left/right lit sides for reverse shots from landmarks. Static asset images may anchor texture with camera/lens/film-stock names; video prompts use visible value, color temperature, falloff, and highlight results, with grain and texture in one line. Temperature targets, fill-light prior, and backlight/low-light rules are in skill `shot-craft`.

## 5. Color ratio and palette

Write the palette as proportion plus real color names ("60% warm ochre, 30% deep charcoal, 10% rust red"), not "moody palette". Extract proportions from the confirmed art style, scene master, or reference images; do not invent a per-shot ratio that fights asset base colors. Give the accent to the place the audience should look. When unifying grading, write one relationship instead of adjectives; art-style scope belongs in the style entity, and the shot adds only this shot's proportions. If the user has not decided the tendency, offer two or three directions from the base relationships in skill `shot-craft` and choose one before adding texture.

## 6. Change the control target by medium

Medium-specific control targets and common misuses are owned by skill `shot-craft`: prioritize what each medium can control (2D flat/cel, 2D watercolor/painting, 3D, live action) and keep the shot's light/color agreement with the medium's base style.

## 7. Stable within a scene, changing between scenes with a basis

Fix the shared base first (medium texture, color relationship, value range, asset protection), then adapt for day/night and interior/exterior. Same location and time state inherit the same base; sub-areas and reverse shots do not start a new style. What unifies across scenes is the relationship and treatment, not the same brightness everywhere. For change, write "trigger → starting state → visible process → end state → affected range", distinguishing real light-source events from subjective expression. Continuous segments inherit the lighting state in effect at the end of the previous one (red emergency light in the first segment means the second opens with red projection and shadow positions, not neutral corridor light, and the door's base color is not rewritten red). Check adjacent segments against adopted results for brightness, warm/cool, shadows, and source states, not only the plan; use skill `visual-review`. Pickups next to live action or existing footage copy main light direction, color temperature, shadow density, and grain from that footage.

## 8. When something goes wrong, locate the layer first

Base color wrong → return to asset design (`references/methods/assetDesign.md` and skill `asset-design` for the affected surface); direction wrong → check space and lit surfaces (skill `shot-craft`); overall color cast wrong → adjust the style entity text (`references/globalStyle.md`). Do not redo all three layers at once; common failures and diagnosis belong to skill `visual-review`.

## 9. When numbers can be written

Numbers need an object, unit, and reference basis; "contrast 70" is undefined. Color values must state whether they are a shadow cast, asset base color, or light color. Light-source color temperature, camera white balance, and final warm/cool are three concepts and cannot be derived from one another. When 2D flat art has no real lighting model, write "cooler / warmer" directly and do not invent a color temperature per color block.

Parameters in a prompt are targets; do not claim the output met them. Do not report exact measurements, weights, kelvin values, or ratios read from an uncalibrated still as observed facts; label known or proposed targets as targets and use relative direction, softness, and color when exact values are unknown. Acceptance looks at the actual image: inspect stills and frames with skill `visual-review`, reuse visible correctly mapped images before requesting missing ones, and diagnose defects against intended facts.
