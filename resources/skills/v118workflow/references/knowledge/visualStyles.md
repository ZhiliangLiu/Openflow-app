# Eleven art styles and visual rules

This file combines v1.1.8's style prefixes, art prompts, and director visual rules into executable knowledge. Read the shared rules first, then read the corresponding section for the confirmed art style; for specific asset design and prompt templates, see [assetDesign.md](assetDesign.md). No access to the legacy repository, legacy prompt service, or legacy models is needed.

## Establish project visual conventions first

Save a "Project visual conventions" entry in `画布/资产.json` recording the chosen style and the decisions below; later assets and every episode reference the same version.

| Dimension | Decisions that must be made |
|---|---|
| Narrative world | Era, region, realistic or fictional, technology level; these determine whether characters and objects can appear |
| Medium | Hand-drawn cel, flat color blocks, stylized 3D, clay stop-motion, or live-action photography; do not mix mutually exclusive rendering methods |
| Character design | Character proportions and facial recognizability, line weight, contour language, clothing forms; do not give everyone the same skin tone, height, or face shape |
| Color | Base colors, main secondary colors, a small amount of accent color, and warm/cool shifts in key passages |
| Light and shadow | Main light source type, direction, hardness, tonal layers; character reference sheets and plot scenes may each use lighting with a clear purpose |
| Materials | How skin, hair, clothing, architecture, and props express the medium, and whether wear marks have a story basis |
| Composition and movement | Spatial layers, common viewpoints, the character of camera movement and character action; specific shots still serve the plot |
| Clarity and prohibitions | Subject recognition requirements, whether fine grain is used, media that must be avoided, overlaid text or unnecessary decoration |

Color values are palette references, not fixed pixels for every image; color temperature, focal length, and lighting ratio express photographic or artistic intent, not precise parameters the model is assumed to support. Write visible effects first, such as "window light on the left illuminates the wall on the right", then add numbers as needed. Skin tone, hair color, and body type are determined by character settings and confirmed designs; do not mechanically sample them from the style palette.

Keep the world position of the main light source, fixed furnishings, and materials at the same location. In reverse shots, the left/right relationship of light within the frame may change; do not treat "the left side of the frame is bright" as a constant rule for all camera positions. Changes caused by time of day, weather, turning on lights, or moving into another space must have a basis.

Scenes usually establish space with a foreground frame, midground subject, and background extension; flat styles express it through occlusion, size, and color-block layers, without forcing lens blur. Asset images must show identity and structure clearly; cinematic shots then choose occlusion, depth of field, and negative space according to the narrative.

Positive prompts should prioritize visible objects and medium features; set negative prompts separately only when the current model supports them, otherwise rewrite them as positive constraints. Do not put "cel" in both positive and negative prompts, or describe live-action photography as PBR engine rendering. A clear subject does not mean banning all grain and motion blur: intentional film structure, lens depth of field, video motion trails, and uncontrolled noise, defocus, or full-frame smearing must be distinguished.

Items in the legacy templates such as banning modern elements, fixing character skin tone and height, fixing light positions, or requiring a certain model are not cross-project rules. Follow the user-confirmed world setting, art style, and current model capabilities. Signs, letters, and screen text that serve the plot may remain in frame; off-screen overlays such as subtitles, watermarks, and title cards appear only when explicitly requested.

## 1. 1990s Japanese anime · `2D_90s_japanese_anime`

**Medium and design**: Hand-drawn cel flat coloring, thin flowing contour lines, even color fields with a few clear shadow layers. The nostalgic, everyday, gentle narrative feel comes from the palette and observation, not from full-frame blur or coarse noise. Character expressions are natural; avoid unjustified large eyes, infantilization, and exaggerated proportions.

**Palette**: Warm yellow `#F5E6D0` and ivory white `#F5F0E8` as the everyday base; pink `#F4D5D5`, sky blue `#87AEC9`, light purple `#D0C4D6`, and amber `#C9A96E` for emotional layers. Overall medium-low saturation, with accent colors only in small areas.

| Situation | Light and color treatment |
|---|---|
| Everyday, school | Soft natural light, a balance of warm yellow/ivory white and gray-blue; keep window frames and character shadows clearly visible |
| Heartflutter, dusk | Pink or pale orange accents, warm rim light from the setting sun, a little cool blue may remain in the background |
| Night, solitude | Pale blue/pale purple environment with warm points from windows or streetlights creating distance |
| Memory | Slightly desaturated colors and slightly raised warmth, while faces and lines remain readable |

**Materials and assets**: Clothing uses fold lines and color fields to express cotton, knit, and uniforms; wood grain and metal reflections are simplified appropriately into hand-drawn textures and highlight lines. Base images may use a warm ivory background. Choose school uniforms, shirts, knitwear, and commuter clothing according to the confirmed era; do not delete equipment required by the script on the grounds of "nostalgia".

**Space and motion**: Windows, corridors, rooftops, streets, and trains form everyday spaces; wind in curtains, leaves, and raindrops can carry emotion. Commonly use steady observation, slow push-ins, natural head turns, and gaze changes; add strong action according to the plot, and do not force every shot to be slow.

**Positive anchor words**: `1990s Japanese anime, hand-drawn cel shading, fine flowing lines, soft warm colors, clear subject, nostalgic everyday texture`. For video, use `hand-drawn cel animation, soft warm tones, clean line art, nostalgic aesthetic`.

**Avoid**: Photorealistic photos, plastic 3D, excessive neon, rough broken lines, large complex gradients, black masses swallowing faces. Do not mistakenly use `no cel-shading` to cancel this style.

## 2. Chinese guofeng anime · `2D_chinese_guofeng`

**Medium and design**: Eastern forms and new Chinese-chic aesthetics combined with Japanese anime cel rendering; delicate brushwork, clean lines, and clear color fields coexist. Classical spirit is expressed mainly through architecture, clothing silhouettes, color, and posture, not by piling up cloud patterns and gold ornaments at random.

**Palette**: Moon white `#E8EAF5`, teal green `#4A9B8A`, and indigo `#2B4C7E` form the main layers; vermilion `#C93752`, gold `#D4AF37`, rouge `#A94A5F`, and ochre `#965E3E` provide passage accents. Medium saturation, with ink-colored lines preserving detail.

| Situation | Light and color treatment |
|---|---|
| Courtyard everyday, warmth | Moon white base, small rouge accents, soft side light or window light |
| Mountain forest, ethereal | Teal green/moon white, a few gold contours, light mist in the distance while the foreground stays clear |
| Hall, celebration | Vermilion and gold dominate, with clear door/window or candle sources; avoid gold light across the whole frame |
| Moonlit night, confrontation | Indigo, ink, and cool moon white; characters' edges or faces have a readable bright side |

**Materials and assets**: Silk is expressed through flat glossy surfaces and flowing folds, metal through short precise highlight lines, and jade through translucent color and soft color fields; do not mix in photorealistic pores or 3D engine parameters. A pale moon-white background helps dark hair and hems stand out.

**Space and motion**: Screens, gauze curtains, carved windows, flying eaves, and corridors create occlusion and layers; sleeves, ribbons, falling flowers, and bamboo leaves add flow. The camera may push in slowly or move lightly; action emphasizes posture and key silhouettes, and decoration must not drown out character behavior.

**Positive anchor words**: `Chinese guofeng anime, new Chinese-chic aesthetics, Eastern forms, cel shading, delicate brushwork, clean lines, tonal layered shadows`.

**Avoid**: Live-action photos, heavy plastic 3D, thick black outlines, dirty black shadows, unjustified Western fantasy or cyber elements; clothing must not pretend to be a new outfit merely by changing color.

## 3. 2D flat design · `2D_flat_design`

**Medium and design**: Solid color blocks, geometric shapes, and even clear contours; simplified facial features and structure. There are no real shadows, gradients, material textures, or 3D volume; a "lighting plan" is translated here into color-block combinations and value areas, and must not be written as realistic lighting.

**Palette**: Blue `#3B82F6`, orange `#F59E0B`, white, and gray as the base; purple `#C084FC`, pink `#FB7185`, light yellow `#FDE047`, and mint `#5EEAD4` as accents. Higher saturation is allowed, but control the number of colors and the area of large color blocks.

| Situation | Color-block plan |
|---|---|
| Everyday, warmth | Orange and ivory white as large areas, blue as support |
| Heartflutter, lighthearted | Pink with orange or light yellow, a few geometric decorations |
| Workplace, rational | Blue, cool gray, and white; rectangles create order |
| Night scene, memory | Deep blue/purple with small yellow dots; memory may reduce overall saturation |

**Materials and assets**: Differences between metal, wood, and cloth are expressed through contours, local color, and a few marker lines; no highlight gradients, fiber micro-textures, pores, or transparency/refraction. Variants keep the original geometric language; cracks use a few clear crack lines, and wet states do not automatically add volumetric light.

**Composition**: Distinguish foreground and background through overlap, size, color-area zoning, and negative space; circles can suggest friendliness, triangles direction, and rectangles stability. Relationships come from the specific layout; there is no need to assign a fixed emotional meaning to each shape.

**Motion**: Clear displacement, contour changes, and concise key actions; static compositions or translations are more reliable. Avoid unjustified realistic lens depth of field, orbiting through space, and gravity/material simulation.

**Positive anchor words**: `2D flat design, vector art, geometric shapes, solid color fills, clean uniform lines, color-block zoning, negative space, no shadows, no gradients`.

**Avoid**: `3D rendering, photorealism, shadows, gradients, textures, realistic lighting`. Era and objects are determined by the project; do not rewrite a modern world just because the legacy template occasionally contained the word "ancient style".

## 4. Mature urban romance animation · `2D_mature_urban_romance`

**Medium and design**: Mature character proportions, cel coloring, clean thin lines, and dramatic low-key lighting. Refined faces and layered clothing serve urban relationship drama; expressions are conveyed through small changes in the eyes, mouth corners, and brow line, without defaulting to chibi or comedic exaggeration.

**Palette**: Pale blue `#B8D4E3`, blue-gray `#7A8B99`, ink `#1A1A2E`, and silver `#C0C7CE` as the cool base; milk pink `#F2D7D5`, amber `#C9A96E`, and ivory white as emotional warm points. Medium-low saturation with stronger light/dark contrast; shadows still retain layers.

| Situation | Light and color treatment |
|---|---|
| Heartflutter, intimacy | Soft warm side light/rim light against a cool background, focusing on gaze and facial reactions |
| Workplace, restraint | Window light with gray-blue/silver materials, clearly separating characters from glass spaces |
| Confrontation, endurance | Hard side light, deeper shadows, tension in the lip line or gaze |
| Reconciliation, memory | Gradually increase amber and pink while preserving the original color continuity |

**Materials and assets**: Suits, shirts, coats, and dresses show tailoring-appropriate folds and material differences; glass, wooden furniture, and metal are expressed through 2D drawing; avoid adding photographic/PBR medium terms for "ultimate detail".

**Space and motion**: Apartment windows, office partitions, cafés, rainy night streets; door frames and reflections create relational distance. Slow push-ins, static reactions, and misaligned gazes suit nuanced dialogue; slight movement of hems and curtains supports emotion.

**Positive anchor words**: `mature urban romance animation, cel shading, clean lines, cinematic composition, dramatic low-key lighting, cool base with warm accents, restrained micro-expressions`.

**Avoid**: Photorealistic photos, 3D plastic texture, uncontrolled fluorescence, overly infantilized faces, fabricated ancient settings. Modern computers, phones, and so on exist according to the script; do not carry over the legacy template's prohibitions that contradict modern settings.

## 5. 3D animation rendering · `3D_anime_render`

**Medium and design**: Stylized 3D with real spatial volume, retaining cel-style clear contours and high-detail but designed materials. A warm urban sense of life coexists with three-dimensional cartoon forms; character proportions follow the confirmed design, and "stylized proportions" and "absolutely no cartoon proportions" must not be required at the same time.

**Palette**: Warm orange `#F5A673`, sky blue `#87AEC9`, pink `#F4D5D5`, mint `#9DC2A5`, amber, and ivory white. Brighter rather than fluorescent, with soft light/dark transitions while contours remain clear.

| Situation | Light and color treatment |
|---|---|
| Early morning, everyday | Soft natural light, warm yellow/ivory white with cool sky light |
| Café, home | Warm side light, with fabric and wood surfaces retaining dimensional layers |
| Work, school | Neutral top light and ambient fill, avoiding an overly warm whole frame |
| Dusk, night | Amber rim light, pink-orange accents; warm lamps contrast with blue space at night |

**Materials and assets**: Clothing has believable folds, metal has stylized highlights, and food has a warm moist surface; skin does not have photo-level pores or wax-figure shine. Model precision focuses on faces, hands, clothing edges, and prop contours.

**Space and motion**: Doors, windows, corridors, and stairs create three-dimensional depth; clouds, car lights, and curtains may move lightly. Action is natural and smooth with reasonable weight; camera movement has a spatial path, and clay's stop-motion rhythm is not applied.

**Positive anchor words**: `3D animation rendering, cel-shaded texture, clean contours, high-detail stylized materials, soft warm cinematic lighting, three-dimensional space`.

**Avoid**: Photorealism, cheap plastic, low-poly, dead black shadows, complete flatness; do not use material terminology to overwrite character recognition descriptions.

## 6. Chinese traditional 3D · `3D_chinese_traditional`

**Medium and design**: High-precision 3D modeling, believable PBR materials, contact shadows, and spatial depth; traditional Eastern forms are the skeleton. Classical spirit comes from structure, craft, and lighting, not from adding depth of field to a 2D illustration.

**Palette**: Moon white `#E0E8F0`, teal green `#4A8C7E`, vermilion `#B22222`, indigo `#3B4B7C`, gold `#D4AF37`, and ink. Overall medium saturation; red and gold may be lavish but must not overpower characters and scene structure.

| Situation | Light and color treatment |
|---|---|
| Palace, celebration | Red and gold with moon white, layered door/window light and lantern light, metal highlights not blown out |
| Mountain forest, quiet | Teal green/moon white, thin volumetric light, separating foreground materials from distant air |
| Indoor warmth | Local rouge/gold warm light; wood, silk, and jade each have different reflections |
| Moonlit night, threat | Indigo/ink cool base, a few warm points or clear rim light |

**Materials and assets**: Silk has fabric sheen and drape; wood has grain and reasonable patina; metal reflection and roughness differ; jade is warm and translucent; ceramics have glaze. Materials are distinct and must not be unified into plastic. Character reference sheets may use mid-gray backgrounds to keep white clothing contours visible.

**Space and motion**: Flying eaves, brackets, tiles, and window lattices have correct construction; screens and gauze curtains participate in transmitting light and occluding. Sleeves, ribbons, and plants move with the wind from a clear source; steady push/pull or light orbiting shows space, and plot action is not limited by "everything in slow motion".

**Positive anchor words**: `Chinese-style 3D, high-precision modeling, PBR physical materials, traditional Chinese colors, Eastern architecture and costume forms, volumetric light, contact shadows, spatial depth`.

**Avoid**: Low-poly, rough textures, uniform plastic reflections, flat illustration, unjustified cyber or Western fantasy; live-action photography is not this branch's default medium either.

## 7. Clay stop-motion · `3D_clay_stopmotion`

**Medium and design**: Hand-sculpted clay characters, miniature sets, and a stop-motion shooting feel. Rounded contours, small finger-press marks, tool scratches, and material imperfections belong to the style and should not all be sanded away as defects.

**Palette**: Cream `#F5E6D0`, terracotta red `#C96E5A`, sky blue `#87AEC9`, light purple `#D0C4D6`, amber, mint, and ivory white. Warm and soft, with the texture of hand-mixed paint.

| Situation | Light and color treatment |
|---|---|
| Everyday, indoor | Soft theatrical side light, cream and terracotta colors, light but visible shadows |
| Nature, fantasy | Miniature plants and warm point light, local accents rather than whole-frame glow |
| Night, memory | Pale blue environment with small warm lamps; memory may reduce saturation but must not erase clay texture |

**Materials and assets**: Hair is modeled from scored strands of clay; do not generate photo-level individual hairs. Faces and clothing may retain sculpting fingerprints; real small pieces of fabric, wood, and metal may be used as miniature props as long as the scale and handmade world stay consistent. Base backgrounds may use warm cream.

**Space and motion**: Tabletops, flower pots, books, and brick walls appear at miniature-set scale; shallow depth of field can strengthen the diorama feel, but the main character's eyes, contours, and key props must remain clear. Action has slight stop-motion stutter and a hand-adjusted feel, and must not all become silky digital 3D.

**Positive anchor words**: `stop-motion clay animation, hand-sculpted, clear clay texture, fine fingerprint marks, miniature sets, soft warm light, shallow depth of field with a clear subject`.

**Avoid**: Smooth plastic toys, overly perfect digital surfaces, flat vector, cel outlines, strong neon, whole-frame blur; high-speed whip pans and continuous rotation without narrative basis break the handmade shooting feel.

## 8. Guofeng cyber 3D · `3D_guofeng_cyber`

**Medium and boundaries**: High-precision 3D and PBR materials, with Chinese forms as the main body; mechanical structures and technological light effects have specific purposes. The legacy knowledge contains both traditional-leaning and explicitly cyber contexts: when there are no technological clues, do not outfit characters with cybernetics or hang neon on buildings on your own.

**Palette**: Traditional bases such as moon white, teal green, and indigo; vermilion/gold as ceremonial layers; cyan-blue or pink-purple glow as controlled accents. Determine the main color of traditional objects first, then the color and brightness of technological components; avoid leaving the whole image as nothing but cyan-purple glow.

| Situation | How traditional structure and the technological layer combine |
|---|---|
| Hall, ritual | Vermilion beams and columns with metal/holographic details, while the structure itself remains recognizable |
| Garden, residence | Window lattices, screens, and wood/jade materials carry small sensors or projection devices |
| Urban business, transport | New Chinese glass curtain walls, mortise-and-tenon-like metal structures, platforms and wayfinding with Chinese geometry |
| Rainy night market, suspense | Chinese alley and sign silhouettes, controlled light strips reflected on wet ground, shadows retaining real materials |

**Materials and assets**: Silk may weave in fine circuitry; jade combines with titanium, bronze with mechanical joints, and traditional crowns with small functional components. Every design must state its carrier, connection method, and purpose; do not paste unrelated glowing symbols on top. Keep interfaces, glow positions, and clothing layers continuous across angles.

**Character recognition template**: `[age/identity], [two or three distinguishing facial and hairline features], [character temperament], [posture and clothing form], high-precision 3D, neutral expression, clear face`. The legacy base character file provided only facial extreme close-up seeds; this workflow further completes facial and front/side/back full-body recognition material, and does not mistake an extreme close-up for a complete character asset.

**Scene reference special case**: Base and derived scenes use a four-direction 2×2 layout around the same center point: upper left front, upper right right, lower left back, lower right left. All four directions share viewpoint height, world positions of buildings and installations, time of day/weather, and light sources; variants inherit the parent image's layout; see [four-direction scene setup](assetDesign.md#chinese-style-cyber-scene-four-direction-setup) for the specific method and template. Storyboard output is a single image, and the four-panel layout of the setup sheet must not be inherited into the final film.

**Space and motion**: Flying eaves, lattice windows, and landscape forms coexist with functional projections; operation comes first, device feedback second. Sleeves and mechanical parts each have weight; steady camera movement and technological changes serve the action, without random shaking, glitch flashing, or light spraying.

**Positive anchor words**: `guofeng cyber 3D, high-precision modeling, PBR materials, Chinese forms as the core, traditional materials combined with functional structures, controlled self-illumination, traditional base colors unified with technological accents`. For a purely traditional context, remove the cyber and glow descriptions.

**Avoid**: Generic cyber cities without Chinese structure, screens full of neon, exposure overflow hiding materials, floating accessories, energy effects without cause and effect. The legacy `prefix.md` only said "no prefix needed", so the executable conventions here come from the art and director rules in the same directory, rather than inventing a legacy prefix.

## 9. Ancient Chinese live action · `realpeople_ancient_chinese`

**Medium and design**: Live-action cinematography set in a classical Chinese world. Natural skin texture, real hair strands, and fabric weight; costumes and architecture follow the confirmed era or fictional setting; describe shootable materials and light sources, and avoid 3D engine terminology.

**Palette and lighting**: Moon white, indigo, ink, and silver-gray form the classical base, with small amounts of amber/gold/rouge for warmth. The color-temperature ranges given by the legacy prefix and director files are not fully consistent; do not fix one value to cover every scene; follow the sources and effects of daylight, moonlight, window light, and candlelight.

| Situation | Light and color treatment |
|---|---|
| Courtyard, daytime | Natural diffused daylight, with clear layers between people and wooden/stone architecture |
| Private room, warmth | Warm candle/window light from the side, with silk and skin not overly bright |
| Moonlit night, solitude | Indigo environment with silver-white edges, local warm lamps, contours still visible in shadows |
| Ritual, confrontation | Light and shadow divided by screens or window lattices, stronger contrast and clear sightlines |

**Materials and assets**: Silk, hemp, and cotton differ in drape and weave; metal, jade, and ceramic reflect differently; skin texture remains after makeup and must not be beautified into a silicone face. Age and wear are determined by the character's and object's history; do not apply uniform aging.

**Space and motion**: Curtains, doorways, corridors, and courtyard plants create framing and depth. Sleeves, hair, and raindrops have physical sources; dramatic scenes use restrained movement, action scenes set speed according to the plot, and camera choices help the audience see action and relationships clearly.

**Positive anchor words**: `ancient Chinese live-action cinematography, natural skin detail, real fabric and materials, clear light-source direction, Eastern classical space, clear subject, cinematic composition`.

**Avoid**: Plastic skin, excessive skin smoothing, 3D game characters, anime, modern objects inconsistent with the setting, uncontrolled overexposure, and heavy filters. Asset reference sheets may be centered and use soft studio lighting; do not carry over the storyboard template's "always ban centered or studio shots".

## 10. Modern urban live action · `realpeople_modern_city`

**Medium and characters**: Restrained, observational contemporary Chinese urban cinema. An ordinary-person feel, natural asymmetrical stance, micro-expressions, and body weight matter more than perfect model poses. Keep pores, fine lines, small moles, flyaway hair, and clothing wear marks; these are recognition clues and must not all be retouched away for "high definition".

**Light source first**: Color comes from real daylight and actual fixtures. Mist gray, urban white, and navy are common bases; morning light, sunset, desk lamps, and streetlights may be warm, while daylight, fluorescent lights, and screens may be cool. State where the main light comes from first, then write reflections and fill light; do not apply a teal-orange or brown filter across the whole film.

| Situation | Executable light recipe |
|---|---|
| Daytime office, relaxed life | Large window light softened by curtains; screens or interior lights only as local fill |
| Warm home, street life | Warm light from desk lamps/pendant lamps/streetlights dominates; cool white shop light may provide local contrast |
| Rainy night alone | Cool daylight environment, warm streetlights reflecting on wet pavement, highlights scattered by rain traces on glass |
| Suspense, late-night vulnerability | Explicit single-side hard light or one small lamp, with faint shapes and detail retained in shadows |
| Dusk turning to night | Sunset fades, blue-purple sky coexists with newly lit warm lamps, and turning lights on has a time logic |

**Cinematography grammar**: 24–28mm can emphasize spatial envelopment, 35mm suits people within their environment, 50mm suits objective observation, 85mm can compress the background and focus emotion, and telephoto can express distance from afar; these are viewpoint suggestions, not parameters current models necessarily have. Slight handheld breathing, gimbal following, static observation, and focus shifts are allowed.

**Asset distinctions**: Characters are facial and front/side/back full-body records from the same studio session, with natural and consistent posture. Scenes are single unpeopled spatial photographs, retaining life traces such as worn floors, fingerprints on window glass, a half-full glass of water, or a crooked chair. Props are single still-life photographs with a real tabletop/gray backdrop paper and natural shadows in a clear direction; do not default to four-panel modeling displays.

**Materials and environment**: Cotton's slight wrinkles, denim's fading, leather creases, fine metal scratches, concrete water stains, and glass reflections show actual use. Local identity is conveyed through architecture, streets, greenery, object forms, and Chinese signage where needed; do not require every prop to have a brand or long accurate text out of nowhere. When the plot requires a new purchase, a brand-new state is allowed.

**Motion and grain**: From shifting weight forward to standing up, from gripping a cup to touching the table and then releasing the fingers, write the causal chain of action clearly; wind in curtains and sweeping car lights have sources. A moderate amount of cinematic fine grain and natural video motion blur may remain, with the subject still recognizable; they must not be eliminated by a generic "no noise/no grain" template.

**Positive anchor words**: `modern urban live-action cinematography, contemporary Chinese city, natural light and practical lighting, real skin texture, worn clothing creases, traces of daily life, restrained micro-expressions`. Add `handheld camera breathing`, `film grain texture`, or `smooth camera movement` per shot; do not stack all of them.

**Avoid**: CG/PBR/game engines, plastic masks, poreless skin smoothing, unjustified brand-new showrooms, runway model poses, excessive neon, and cheap filters. Do not merge this branch into the polished sweet-romance realism below.

## 11. Urban sweet romance live action · `realpeople_urban_modern`

**Medium and design**: Live-action realistic photography, warm everyday life, direct relationship expression, more polished modern styling, and strong light/dark contrast. Keep skin and material detail and pursue "real but attractive"; keep this separate from the previous branch's observational, incidental, and rough everyday feel.

**Palette**: Off-white `#F5F0E8`, premium gray `#8A8A8A`, and cool blue `#5E7485` as the urban base; cream pink `#F4D7D5` and amber `#C9A96E` for intimate focus; silver `#C0C7CE` and beige gray for modern materials. Medium-low saturation, strong contrast, cool base with warm accents, rather than uniformly low-contrast and airy throughout.

| Situation | Light and color treatment |
|---|---|
| First meeting, everyday | Off-white/gray base, local warm light, clear light/dark separation between subject and background |
| Work, conflict | Gray/cool blue, cool white ambient light and deeper shadows, keeping facial detail |
| Heartflutter, date | Warm side light falls on the focus of the relationship, cream pink/amber accents |
| Reconciliation, night walk | Cool first, then warm; night window light or streetlight warm points coexist with a cool background |

**Materials and assets**: Suit tailoring, shirt fabric, glass reflections, metal devices, and wooden furniture must be clear and believable. Hair layers are clear but not wig-like; character skin tone and proportions are still determined by the specific person. Accessories can strengthen recognition but must not be added or removed arbitrarily between shots.

**Space and motion**: Apartments, offices, cafés, subways, elevators, and corridors express commuting and pauses; window frames, glass, and doorways express distance between people. Gentle slow push-ins, following, and reaction shots can strengthen relationships; key actions and gaze directions are made specific.

**Positive anchor words**: `modern urban live-action photography, strong contrast, clear skin and fabric detail, modern tailoring, real materials, cool base with warm accents, warm relationship expression`.

**Avoid**: Animation/CG media, excessive skin smoothing, low-contrast heavy soft focus covering everything, strong neon pollution, unjustified ancient costumes and architecture. City light boxes required by the plot are allowed; do not copy the legacy text's contradictory statements that propose neon night scenes while banning all modern color.

## Applying style to assets and storyboards

1. Choose the medium and main visual rules from the branches above; for a mixed style, state explicitly which is the main body and which dimensions are mixed, and treat it as a proposal pending confirmation; do not mix silently.
2. Record the specific palette, character design boundaries, scene light sources, and material expression in the asset canvas; write "which rules are adopted and which are adjusted for this series' setting", not just the style name.
3. Take only the rules relevant to that asset type in each asset prompt. Do not stuff a full set of urban space terms into a character reference sheet; do not mix characters into scene assets; do not mix an actor's hands into props.
4. Storyboards inherit the confirmed assets' faces, clothing, space, and base light/color, and adjust only shot size, camera position, action, and expression per shot. Emotional color changes the director needs must state the triggering scene and continuity.
5. Check whether positive and negative terms conflict, whether materials cross media, and whether detail covers recognition features; judge whether the style holds only after actually reading back the image; writing it in the prompt does not mean the generated result achieved it.
