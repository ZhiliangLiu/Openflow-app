# Light and color

The light-and-color method shared by assets and shots: how many layers color has, where light comes from, how to write it into prompts, and how to avoid jumps across shots.

The art style text frozen in the Library style entity (`entities/<style-id>.xml`) governs "what this film looks like"; this document governs "how this shot's light and color land within the art style" and does not change the art style.

For the concise practical checklist, load `lighting-and-color`; `visual-style` owns the style entity and its enduring treatment, `reference-analysis` owns inspecting actual reference pictures and assigning ownership, and `spatial-composition`/`character-blocking` own placements and staging that light must stay consistent with.

## 1. Separate three layers: base color, lit response, grading

| Layer | What it determines | Where to write it |
|---|---|---|
| Asset base color and surface | The inherent color, texture, roughness, or translucency of clothing, hair, walls, and props | Asset anchors and preservation items |
| Ambient light and material response | Where light comes from, what it illuminates, the light/dark relationship; how the same surface reflects or transmits light | Scene state, the shot's space and lighting |
| Final color treatment | White balance, overall color cast, relationship of value and saturation, contrast, texture | The art style text in asset images (carried into video by reference images) + the shot's style block |

**Define base color first, then read the current time of day and real light sources, and only then decide overall color.** A white shirt can appear warm under a warm lamp, but the asset is still white; do not write the blue from a night-scene reference as the clothing's base color. Post-production warm/cool treatment cannot conjure a window out of nowhere or change the event of turning on a light; real lighting changes also do not require dyeing all clothing and skin the same color.

Within one shot, the three layers combine into one compatible description; do not deliver two competing lighting and grading instructions.

## 2. Write the viewing task first, then choose the means

"Cinematic", "oppressive", and "warm" are only directions; rewrite them as viewing tasks: "first see her clench the envelope, then realize there is someone behind the door". Plot facts (time, weather, the event of turning on a light, character recognition colors, spatial structure) must not be rewritten by style words.

First decide the relationship between light/color and the scene's emotion: support the emotion from below, contrast hidden turbulence with bright everyday imagery (for example, the whole family eats in a warm, bright kitchen while someone under the table hides a dropout notice in a bag), remain restrained and neutral, or cut into the character's subjective feeling. **Do not apply a filter per emotion**—do not turn on red light because of an argument, tint blue because of sadness, and certainly do not change the color tone with every line in the same scene. Then choose means according to the image problem:

- **Necessary information is hard to see** → handle value first: whether hands, faces, and objects merge into the same value as the background; adjust local contrast, shadow density, or highlight roll-off, not overall contrast across the whole frame. When shadows carry a color cast, separate "darkness" and "color cast" (for example, "keep the darkness under the cabinet, reduce the cool green cast pressing on the brass"); lifting blacks too high washes out contours, and crushing highlights kills the glow of the fixtures themselves.
- **Clear but the wrong focal point** → handle color competition: find the color block stealing attention, reduce background saturation, or separate a small amount of existing color from the main color; composition can also solve it. Primary and secondary colors govern screen area and contrast, not a temporary costume color change for a character; when adjusting only one area, state the range, and do not pull skin tone and recognition colors away together.
- **Normal in one shot, color shifts across shots** → find a common reference: use the same material under similar light to distinguish real light-source changes from white-balance drift. For warm/cool, first define what color a neutral gray/white object appears in the frame, then discuss overall color cast; do not treat the practical's color temperature directly as the whole film's white balance.

Close every choice with one verifiable sentence: "the edges of tools in the dark are discernible, the warm bright area on the cabinet surface is preserved, the red packaging in the background is made less prominent". When adding midtone thickness, grain, or softening, first confirm it will not cover action, on-screen text, or material differences.

## 3. Six steps for using light

1. **Find the basis**: existing windows, doors, lamps, fire, glowing objects, and switch states; when an off-screen light source can be reasonably inferred, mark it as a proposal
2. **Define the viewing focus**: what needs to be recognized at this moment—face, hands, action silhouette, exit, or object—not always the brightest face
3. **Organize value**: main bright areas, necessary shadows, background layers; irrelevant detail may recede
4. **Choose hard or soft**: use hard edges for clear shadows or strong form separation, soft edges for gentle transitions
5. **Check spatial consistency**: use real anchors for direction, such as the window side, outside the door, near the desk lamp; do not move the light source to another side when the camera position changes
6. **Check the action range**: a character walking from light into shadow changes with position; opening a door, occlusion, and turning off a light have order and end states. If something must still be visible after the light goes out (such as putting a key in a drawer), first check whether the space has an existing basis such as light under the door or a streetlight outside the window, or move the action before the light goes out; do not conjure a window or a moon in the generation prompt to save the scene

The key light shapes the form, while ambient or bounce light retains shadow information; whether to add a separation light is decided by readability, and three-point lighting is not the default. Dark-clothed characters do not necessarily need rim light; background value, posture, and negative space can separate them. Low illumination does not mean crushing everything to black, and low contrast does not mean the whole frame has the same brightness; the hardness of light is read from the transition at shadow edges, not replaced by warm/cool or light/dark, and "soft light" is not an obligatory recipe for cheerful scenes.

## 4. The lighting contract: eight items that go into the prompt

The six steps are the idea; when writing the lighting block of a video prompt, write all eight items:

| Item | Example wording |
|---|---|
| Key light source | Overcast daylight outside the window / one tungsten desk lamp on the table |
| Direction | From the back right of the frame, elevation about 8°, shadows falling front left |
| Which side the camera is on | Camera on the shadow side (side backlight) / camera on the bright side (front light) |
| Subject's lit and shadow sides | The left half of the face is in light, the right half sinks into shadow |
| Background brightness | Background one stop brighter than the subject / background darkened until only the silhouette remains |
| Exposure priority | Expose for the window, allow the face to fall into deep shadow / expose for the face |
| Allowed highlights | List one by one: wet curb, steel pipe edge, one catchlight |
| Lighting ratio | Bright side to shadow side about 2:1 (soft) or 4:1 (strong) |

- **Write color temperature as numbers**: key light 3400K, shadow-side daylight 6800K, sodium lamp about 2000K (change according to the actual source). When two color temperatures share a scene (such as warm interior lamps plus cool daylight outside the window), state which side each illuminates and where they transition.
- **Write light/dark as ratios**: writing only "high contrast" equals writing nothing.
- **Give the eight items enough body**: the lighting block in a video prompt usually needs a full paragraph (writing only "dusk, backlit, very warm" produces flat light with an orange filter).
- **Lighting failures to prevent** (flat light, beauty fill, studio key light, plastic highlights) are not part of the eight items and do not go into the descriptive lighting body: first lock them down with positive states in the lighting block ("the face stays in deep shadow, detail revealed only by rim light and ground bounce; all light comes from sources visible in frame; highlights fall only on real wet surfaces and metal edges"), and when a negative constraint is truly needed, put it in the constraints and never contradict yourself (asking for a silhouette while also writing "all faces clearly visible" in the lock).
- **One spatial light direction per scene**, including reverse shots: the test is whether the light source is still on the same side of the space in the reverse shot. A reverse shot changes the viewing direction, so light stays fixed relative to the room's landmarks but must be recalculated relative to the camera and frame left/right (in the front shot, window light comes from frame left and lights his left face; in the reverse shot facing the other person, the same window is at frame right and lights the other person's right face). Do not mechanically copy "left face lit" into the reverse shot.
- **Static asset images and dynamic video are separate lanes**: image assets may anchor texture with camera body, lens, or film stock names as needed; video models barely respond to equipment words, so write lighting and texture purely as visible value, color temperature, falloff, and highlight results. Write grain and texture in one line only; stacking three lines fights the model's built-in texture.

**Models have a strong fill-light prior**: without an exposure priority, faces will always be filled bright. For backlight, lock it down:

> The subject is always between the camera and a brighter background, with the camera on the subject's shadow side. Expose for the background; the face stays in deep shadow, with detail conveyed only by rim light, wet highlights, and a small catchlight in the eyes. The frame is held by the silhouette and contours.

If the previous version still came out flat with a filled face, add a hard lock directly in the exposure priority: **"Expose the entire shot for the backlight and bright background, never fill the face; allow the face to sink into compressed deep shadow, with the frame held by silhouette and contour lines."**

For natural low illumination:

> Natural light only: [time of day / source], dark and cool, deep shadows, real falloff, strong light/dark contrast, overall low-key and slightly underexposed. Every source is small and contained within its own range; light falls only on the scene.

## 5. Color ratio and palette

- Write the palette as **proportion + real color names**: "60% warm ochre, 30% deep charcoal, 10% rust red"; do not write "moody palette". Extract proportions from the confirmed art style, scene master, or reference images; do not invent a new ratio for each shot that fights the asset's base colors.
- Commonly use 60:30:10: primary / secondary / accent. Give the accent color only to the one place the audience should look.
- When unifying grading across boards and shots, write one relationship instead of a string of adjectives: "low saturation, cool gray dominant, [warm element] is the only warm contrast, shadows compressed, restrained natural grade, soft low contrast". If this belongs to the art style scope, it should already be in the art style text; in the shot, add only this shot's proportions.
- When the user has not yet decided the light/color tendency, offer two or three directions from four base relationships for comparison: **restrained natural layers** (converge color casts, rely on composition and action for focus), **soft highlights and midtones** (suppress harsh highlights and hard contrast while keeping contours from washing out), **limited warm/cool separation** (use existing source color differences to pull the subject out of the background, without painting every night scene in the teal-orange formula), **small bright areas with dense shadows** (tell the story through strong contours and occlusion order, without swallowing action that must be seen). Choose one main relationship first, then add a small amount of texture; do not stack fade, heavy grain, strong glow, and sharpening all at once.
- Prevent "one word pushing the tone into caricature": clamp both ends and state what each end is ("realistic enough to see pores, but not the gray of a bleak documentary").

## 6. Change the control target by medium

| Medium | Prioritize control of | Common misuse |
|---|---|---|
| 2D flat / cel | Character main colors, line art, shadow color-block shapes and edges, value hierarchy between subject and background | Adding real skin scattering, complex reflections, random gradients, making it plastic 3D |
| 2D watercolor / painting | Color-block blending, edge hardness, consistent paper or brushwork, clear key contours | Treating hard black lines and hard-edged shadows as mandatory for all 2D |
| 3D (stylized or realistic) | Volume, light-source relationships, bounce color, roughness and highlights, necessary translucency | The same gloss for all materials; unjustified fog, depth of field, rim light |
| Live-action footage | Exposure relationships, believable sources, skin-tone variation, costume recognition, highlight roll-off | Smoothed skin, uniform skin tone, heavy filters hiding lighting contradictions |

For 2D, first check whether color blocks remain distinguishable when scaled down; line art may be black, colored, or softened, shadow color-block area and edges must be stable across shots, and when atmosphere light tints the scene, character main colors must remain recognizable. When non-realistic comic drama encounters high-energy power bursts, dark auras, or strong emotional impact, prioritize enlarging the area contrast between light and dark blocks, deepening hard-edged shadows, or cutting to a high-contrast monochrome background, and add a sharp bright contour edge or local glow anchor; do not apply realistic 3D soft scattering, and do not let the glow blur facial features or line art. For 3D, check material differences first: matte cloth and metal should not share the same highlight; transparent objects are not opaque objects lightened; translucency goes only to materials such as skin, wax, and thin leaves. Use fog, depth of field, and glow only when there is a basis and they do not hide information. For the realistic direction, preserve each character's own skin-tone differences; do not paint everyone's face in the same pink-orange in the same scene.

## 7. Stable within a scene, changing between scenes with a basis

First fix the shared base: medium texture, overall color relationship, value range, asset protection; then make necessary adaptations for day/night and interior/exterior. The same location and time state inherit the same base; sub-areas and reverse shots do not start a new style.

What is unified across scenes is the relationship and treatment, not the same brightness everywhere. When change is truly needed, write "trigger → starting state → visible process → end state → affected range", distinguishing real light-source events from subjective expression. When the same space is split into multiple continuous segments, the next segment's starting state must inherit the lighting state already in effect at the end of the previous one (for example, if the character walks under a red emergency light in the first segment, the second segment must open with the red light projection and shadow positions, not reset to neutral light at the corridor entrance, and the door panel's base color must not be rewritten as a red door; if the light goes out midway, state when it goes out and what faint light remains).

Check adjacent segments against **adopted real results** for brightness, warm/cool, shadows, and light-source states, not only the parameters written in the plan. When generated pick-up shots accompany live action or existing footage, copy the main light direction, color temperature, shadow density, and grain directly from the existing footage; do not start from scratch.

## 8. When something goes wrong, locate the layer first

- Base color changed incorrectly → return to asset design (`character-design`, `prop-design` or `environment-design` for the affected surface)
- Direction wrong → check space and lit surfaces
- Overall color cast wrong → adjust the style block (`visual-style`)

Do not redo all three layers the moment you find a problem.

| Symptom | Cause | Fix |
|---|---|---|
| Flat light, face filled bright | Fill-light prior; exposure priority not written | Lock exposure priority, allow the face to fall into deep shadow; if still flat, change to a side-backlight composition |
| No true black | Exposure priority and background brightness missing | Fill in all eight items of the lighting contract |
| Whole body oily, highlights everywhere | Highlights not enumerated | Allow only the listed highlights |
| Light direction changes across shots; front and reverse shots look like two sets | Light not treated as a continuous physical fact, or reverse-shot frame left/right not recalculated | One spatial light direction per scene; in reverse shots, recalculate which side of the frame the light is on and which half of the face it lights, using landmarks |
| Light/dark differences random | "High contrast" is only an adjective | Write ratios (such as 2:1, 4:1) |
| Shadow directions conflict, or a rainy night uses noon color temperature, or firelight turns cold white | Light direction and color temperature not bound to a specific physical source | State the single key light's side, elevation, shadow direction, and specific color temperature in K |
| People and background stick together with no depth | Subject and background have similar value and hue | Separate the brightness levels of background and subject (darken the person into a silhouette against a bright scene, or brighten the lit side against a dark scene) |
| Grading and reference images are disconnected; main colors jump between shots | The 60:30:10 ratio was hard-coded away from the reference | Extract primary/secondary color proportions from adopted reference boards and the art style, and reuse them across shots |
| Grain so heavy it looks like noise | Texture written repeatedly | Keep one line only |
| Two lavish interiors look like the same set | Distinguished only by "lavish" | Distinguish by craft and era: distressed versus polished |
| Every shot is dragged back to the modern day | The era is only a setting, not a rule | Write the era as a rule, into the art style and every board |

## 9. When numbers can be written

Numbers need an object, unit, and reference basis; "contrast 70" is undefined and cannot be reused across software. Color values must state whether they are a shadow cast, an asset base color, or a light color. Light-source color temperature, camera white balance, and the final warm/cool of the image are three concepts and cannot be derived from one another. When 2D flat art has no real lighting model, write "cooler / warmer" directly, and do not invent a color temperature for every color block.

Parameters in a prompt are target descriptions; do not claim the output has met them based on that. Do not report exact measurements, weights, kelvin values or ratios read from an uncalibrated still as observed facts; label known or proposed design targets as targets and use relative direction, softness and color when exact values are unknown. Acceptance looks at the actual image: inspect adopted stills and frames with `view_reference`, reuse visible correctly mapped images before requesting missing ones, and load `visual-review` to diagnose visual defects against the intended facts.
