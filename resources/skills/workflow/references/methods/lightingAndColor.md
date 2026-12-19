# Light and color

The light-and-color method shared by assets and shots: where light comes from, how it lands within the art style, and how to avoid jumps across shots.

The art style text frozen in the Library style entity (`entities/<style-id>.xml`) governs "what this film looks like"; this document governs "how this shot's light and color land within the art style" and does not change the art style. Shot lighting craft and the eight-item contract belong to `lighting-and-color`; the style entity and enduring treatment to `visual-style`; inspecting actual references to `reference-analysis`; placement and staging that light must stay consistent with to `spatial-composition` and `character-blocking`.

## 1. Separate three layers: base color, lit response, grading

| Layer | What it determines | Where to write it |
| --- | --- | --- |
| Asset base color and surface | Inherent color, texture, roughness, or translucency of clothing, hair, walls, and props | Asset anchors and preservation items |
| Ambient light and material response | Where light comes from, what it illuminates, the light/dark relationship, how the same surface reflects or transmits light | Scene state, the shot's space and lighting |
| Final color treatment | White balance, overall color cast, relationship of value and saturation, contrast, texture | Art style text in asset images (carried into video by reference images) + the shot's style block |

Define base color first, then read the current time of day and real light sources, and only then decide overall color. A white shirt can appear warm under a warm lamp, but the asset is still white; do not write the blue from a night-scene reference as the clothing's base color. Post-production warm/cool treatment cannot conjure a window or change the event of turning on a light; real lighting changes also do not require dyeing all clothing and skin the same color. Within one shot the three layers combine into one compatible description; do not deliver two competing lighting and grading instructions.

## 2. Write the viewing task first, then choose the means

"Cinematic", "oppressive", and "warm" are directions; rewrite them as viewing tasks ("first see her clench the envelope, then realize there is someone behind the door"). Plot facts (time, weather, the event of turning on a light, character recognition colors, spatial structure) must not be rewritten by style words. Choose the light/color relationship to the beat—support it, contrast hidden turbulence with ordinary brightness (the family eats in a bright kitchen while someone hides a dropout notice), stay neutral, or enter subjective feeling—without applying a filter per emotion or changing tone with every line. Close each choice with one verifiable sentence: "the edges of tools in the dark are discernible, the warm bright area on the cabinet surface is preserved, the red packaging in the background is made less prominent". When adding midtone thickness, grain, or softening, first confirm it will not cover action, on-screen text, or material differences. The full craft method is in `lighting-and-color`.

## 3. Six steps for using light

The craft sequence—find the light basis in the space, define the viewing focus, organize value, choose hard or soft edges, check spatial consistency from anchors, and check the action range (light changes, door opening, occlusion, turning off a light have order and end states)—is owned by `lighting-and-color`. In this workflow, use it to keep light tied to real sources, predetermine the light basis in the scene state, and avoid conjuring windows or moons to rescue a shot.

## 4. The lighting contract: eight items that go into the prompt

Write all eight items in the lighting block of a video prompt: key light source; direction and elevation; which side the camera is on; the subject's lit and shadowed sides; background brightness; exposure priority; allowed highlights; lighting ratio. The wording templates, color-temperature targets, backlight/low-light locks, and the model's fill-light prior are in `lighting-and-color`. The eight-item list is also a required Seedance block in [seedance](formatRules/seedance.md). Still write light/dark as target ratios and give color temperature per named source; "high contrast" or "dusk, backlit, very warm" alone equals writing nothing. Write lighting failures as positive states, and keep one spatial light direction per scene, recalculating frame left/right lit sides for reverse shots from landmarks. Static asset images may anchor texture with camera/lens/film-stock names; video prompts use visible value, color temperature, falloff, and highlight results, with grain and texture in one line only.

## 5. Color ratio and palette

Write the palette as proportion plus real color names ("60% warm ochre, 30% deep charcoal, 10% rust red"), not "moody palette". Extract proportions from the confirmed art style, scene master, or reference images; do not invent a per-shot ratio that fights asset base colors. Give the accent to the one place the audience should look. When unifying grading across boards and shots, write one relationship instead of a string of adjectives; if it belongs to the art style scope it is already in the art style text, and the shot adds only this shot's proportions. When the user has not decided the light/color tendency, offer two or three directions from the four base relationships in `lighting-and-color` and choose one main relationship before adding texture.

## 6. Change the control target by medium

Prioritize what each medium can control: for 2D flat/cel, character main colors, line art, stable shadow color-block shapes and edges, and value hierarchy, without adding realistic scattering or plastic 3D gloss; for 2D watercolor/painting, color-block blending, edge hardness, and consistent paper/brushwork; for 3D, volume, light-source relationships, bounce color, roughness/highlights, and translucent materials only where justified; for live-action footage, exposure relationships, believable sources, skin-tone variation, costume recognition, and highlight roll-off without smoothed or uniformly toned skin. The full medium table and misuse lists are in `lighting-and-color`.

## 7. Stable within a scene, changing between scenes with a basis

Fix the shared base first (medium texture, overall color relationship, value range, asset protection), then adapt for day/night and interior/exterior. The same location and time state inherit the same base; sub-areas and reverse shots do not start a new style. What is unified across scenes is the relationship and treatment, not the same brightness everywhere. When change is needed, write "trigger → starting state → visible process → end state → affected range", distinguishing real light-source events from subjective expression. Continuous segments inherit the lighting state already in effect at the end of the previous one (if a character walks under a red emergency light in the first segment, the second opens with the red light projection and shadow positions, not neutral corridor light, and the door's base color is not rewritten as red). Check adjacent segments against adopted real results for brightness, warm/cool, shadows, and source states, not only the plan; pickups next to live action or existing footage copy main light direction, color temperature, shadow density, and grain from that footage.

## 8. When something goes wrong, locate the layer first

Base color wrong → return to asset design (`character-design`, `prop-design`, or `environment-design` for the affected surface); direction wrong → check space and lit surfaces; overall color cast wrong → adjust the style block (`visual-style`). Do not redo all three layers at once. The symptom/cause/fix table is in `lighting-and-color`.

## 9. When numbers can be written

Numbers need an object, unit, and reference basis; "contrast 70" is undefined. Color values must state whether they are a shadow cast, an asset base color, or a light color. Light-source color temperature, camera white balance, and the final warm/cool of the image are three concepts and cannot be derived from one another. When 2D flat art has no real lighting model, write "cooler / warmer" directly and do not invent a color temperature for every color block.

Parameters in a prompt are target descriptions; do not claim the output met them. Do not report exact measurements, weights, kelvin values, or ratios read from an uncalibrated still as observed facts; label known or proposed design targets as targets and use relative direction, softness, and color when exact values are unknown. Acceptance looks at the actual image: inspect adopted stills and frames with `view_reference`, reuse visible correctly mapped images before requesting missing ones, and load `visual-review` to diagnose visual defects against intended facts.
