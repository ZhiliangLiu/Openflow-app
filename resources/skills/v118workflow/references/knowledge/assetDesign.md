# Asset design, variants, and prompt methods

This file combines character, scene, and prop guidance for each v1.1.8 art style with the three derivative types and image/video visual constraints. Before extracting assets, read "Design basis and canvas records"; then read the section, templates, and acceptance items for the type of asset you are producing. For art style selection and differences, see [visualStyles.md](visualStyles.md); for actual canvas tool operations, see [canvasOperations.md](../canvasOperations.md).

## Design basis and canvas records

The single master record for all assets lives in `画布/资产.json`; `画布/剧本.json` provides the source of facts, and episode production canvases only reference confirmed versions. Knowledge files provide design methods and do not add characters, props, or plot to the script.

First distinguish three kinds of information: facts the script states explicitly, references the user has given, and unconfirmed art choices. For unknown hairstyles, clothing, or structures you may propose concrete options, but mark them as proposals. Art style cannot substitute for character personality, and still less may the gender, height, skin tone, and facial feature defaults of an old template be applied to every character.

Each asset description node stores at least the following design card; these are content requirements, not invented node fields.

| Item | Content to record |
|---|---|
| Identity and source | Unique name/aliases, category, episodes/scenes, script basis or user reference |
| Core recognition | Character face/hair/silhouette, scene layout landmarks, prop shape and function |
| Visual conventions | Style used, specific palette, material expression, background, and presentation method |
| Light source and composition | Base light position, hardness, light-dark relationships, views/camera positions, and details that must be clearly visible |
| Facts and proposals | Which items are confirmed and which are pending choices that fill in visual information |
| Variants | Real references to the parent asset and parent image, invariants, what alone may change, applicable episodes/scenes |
| Execution and adoption | Final prompt, actual reference inputs, confirmed parameter ranges, candidate images and adopted image references, status |

Confirm reusable designs before writing generation prompts. Changes to base characters, spatial layout, or style affect downstream work: record the affected variants and storyboards and return to the corresponding confirmation point; do not overwrite the master record and pretend downstream work is still valid.

## Characters: recognition first, then styling

### Building differentiated base characters

Derive appearance from identity, age stage, living environment, personality, and narrative function; do not replace design with "beautiful/handsome/high quality". Determine at least two or three features that stay distinguishable across angles, and avoid different characters sharing the same template face.

| Dimension | Observable choices |
|---|---|
| Head and face outline | Long/round/square, cheekbone-to-jaw relationship, forehead width, chin shape; do not merely change the name |
| Facial structure | Brow shape, eye aperture and spacing, bridge of the nose, lip shape, ear shape; keep the combination instead of piling on "refinement" |
| Skin and hair features | Skin tone established by the setting, hairline, hair color, length, part, curly/straight, facial hair, small moles or scars |
| Physique | Height relationships, build, shoulders and neck, center of gravity, natural stance; children and the elderly follow their actual age |
| Base clothing | Complete clothes and shoes that match era, identity, occupation, and daily state, ready for later costume changes |
| Temperament | Expressed through gaze, relaxed or tense brows and eyes, mouth corners, and stance; the base image favors neutral micro-expressions |

For live-action urban films, observation directions such as cool restraint, gentle listening, brisk competence, youthful directness, and streetwise experience each change bone structure, gaze, expression, and signs of life; do not bind these directions to a particular gender, skin tone, or height. Keep natural skin texture, flyaway hair, and moderate asymmetry, and avoid turning every character into a retouched advertising model.

### Facial close-up plus complete three-view

In one image, show from left to right a facial close-up, front full body, side full body, and back full body. The close-up runs from the complete top of the head to around the collarbone, with the face large enough; the three full-body views run from the top of the head to the soles of the feet without cropping hair ornaments, hems, or shoes. The side view is about 90° and the back view about 180°, with front, back, and side features corresponding to one another.

- Same person, same hairstyle, same physique, same set of clothes; buttons, plackets, patterns, pockets, belt, shoes, and accessories in the same positions.
- The simple background differs in value from the subject; lighting is even and preserves structure. Light gray is common; Japanese animation can use ivory white, Chinese-style 2D can use moon white, clay can use warm cream, and live-action urban film can use medium-gray seamless paper.
- The live-action branch is understood as a four-angle record of the same person in one studio session, retaining natural weight and avoiding a mannequin-like stance; 3D/2D uses the corresponding medium's expression and must not mix in photography terms.
- A wide frame makes side-by-side placement easier, but choose only a ratio the current model actually supports. If one output cannot hold everything clearly, explain and confirm a split-image plan first, while still keeping the face and the complete front/side/back reference set.
- The old Chinese-style cyber base template has only an extreme facial close-up; this process retains its "differentiated faces" method and then completes the full-body reference uniformly; one face must not be treated as a finished character design.

### Character styling layers and variants

| Layer | Design decision | Boundary to preserve |
|---|---|---|
| Base identity | Confirmed face, physique, skin/hair identification points, and base stance | A costume change must not turn them into another person; an explicit transformation requirement separately records the structures allowed to change |
| Makeup | Bare skin, everyday, occasion, ceremony, or story state; specific changes to brows and eyes, cheeks, lips | Props, weather, and action words do not automatically trigger heavy makeup; the character remains recognizable after makeup |
| Hair/hairstyle | Combing, tying, updos, braids, and necessary hair ornaments | Hairline, hair color, and unauthorized length stay unchanged; side and back structures correspond |
| Inner layer | Neckline, sleeve length, fabric, and color of the layer against the body | Layer relationships are plausible, with no intersections or floating |
| Main garment/coat | Silhouette and cut determined by era, occasion, temperature, and identity | Front, side, and back are the same garment; weight and folds match the material |
| Shoes and accessories | Complete footwear, belt, jewelry, glasses, hat, bag | No missing shoes; accessories sit on the body and do not float or embed in skin |

A morning at home can use bare skin and loose hair; commuting uses moderate grooming and well-fitted clothes; a formal meeting reinforces tailoring and localized makeup; a wedding or ceremony can use full makeup and styling. The above are proposal methods; do not automatically add makeup or accessories to every character. Layering in modern outfits needs a weather or occasion reason; traditional outfits value the forms of collar, placket, belt, skirt or robe, and shoes; cyber variants must explain how traditional carriers connect to functional components.

A character variant uses the confirmed parent image as a real input and states the preserved items and changed items. A costume reference sheet does not add a handheld phone, coffee cup, weapon, or background story action; these are integrated through separate props and storyboards. A significant transformation may change confirmed body structure, but must record recognition continuity and new boundaries.

## Scenes: building reusable spaces

### Base scene design

First determine the location's function, era and region, interior/exterior, primary users, and story routes, then design the structure. Most styles use a single representative main view that clearly shows entrances, exits, main activity areas, and fixed landmarks; Chinese-style cyber uses the four-direction setup below and must not substitute a pretty partial view for a complete space.

| Layer | Design content |
|---|---|
| Fixed skeleton | Positions and relationships of walls, doors and windows, stairs, columns, roads, waterfronts, etc.; must support characters actually walking |
| Main furnishings | Purpose, material, and orientation of tables, cabinets, beds, screens, bars, workstations, etc. |
| Foreground, midground, background | Door frames, branches, or furniture edges as foreground; activity area in the midground; corridors, windows, or distant mountains as background extension |
| Light sources | Which direction the windows face, which lamps, sun position and time of day, where shadows and reflections fall |
| Environment | Season, weather, vegetation, ground condition; tree species match region and season |
| Signs of life/history | Wear, repairs, arrangement, dust related to the location's history; not a default of universal dilapidation |

Asset scenes contain no people, human shadows, body outlines, or silhouettes. An empty scene can still tell a story: a chair not pushed back and a half-full glass of water mean someone just left; neat chairs and a switched-on projector mean an event is about to begin; hooks on the wall and an old outline on the floor mean someone moved out. Details must match the script and must not imply events that did not happen.

For modern interiors, choose functional structures from apartments, offices, meeting rooms, cafés, convenience stores, hospitals, and classrooms; for exteriors, choose spatial skeletons from streets, old alleys, residential compounds, rooftops, subway entrances, and riverbanks. Traditional spaces focus on courtyards, corridors, halls, window lattices, flying eaves, and wooden or stone construction. Cyber spaces start with recognizable Chinese structures and then add technology systems; do not replace architecture with neon.

Start composition from eye level or an angle that clearly explains the layout. Live-action urban film can use a 24–35mm wide-angle or standard view with a larger clear range; flat styles use color-block occlusion and scale relationships; clay uses miniature sets and moderate depth of field. Lens numbers are artistic expression; actual parameters follow the current tools.

### Chinese-style cyber scene four-direction setup

`3D_guofeng_cyber` is the exception among the 11 legacy art styles in how scenes are presented; both base and derivative scenes keep four-direction reference. The other 10 still default to a single image, and this layout is not extended to all styles.

- Same center point, same eye height, changing only orientation: upper left facing forward 0°, upper right facing right 90°, lower left facing backward 180°, lower right facing left 270°, arranged 2×2. This is not photographing four facades while walking around the building from outside the scene.
- Small spaces can use human eye level, and large urban scales can use a confirmed high-altitude center viewpoint; once the parent image is confirmed, variants keep that center point and height, and a high-altitude parent image is not suddenly lowered to the 1.6 m default of the old derivative template.
- Buildings, entrances, passages, cyber installations, and fixed furnishings have unique positions in the same world; boundaries, materials, season, and weather match across adjacent directions. Natural light and artificial light such as neon keep their world positions, and illumination and shadows change plausibly with viewing direction; do not require every cell to be lit from the same side of the frame.
- The legacy 1:1 ratio suits a 2×2 arrangement; the actual ratio and resolution must be supported by the model and confirmed. If four cells cannot show the scene clearly, state the gap and confirm splitting into four reference images of the same scene; the four images jointly belong to the same scene and version in the asset canvas, and you cannot claim that a single one-direction image has completed the reference set.
- When a storyboard references it, state which direction is used and its spatial relationship; the output remains a single image for that shot, and the four-cell asset reference layout is not carried into storyboards or video.

### Scene variants

| Variant | Must preserve | What may change and its knock-on effects |
|---|---|---|
| Time of day | Location structure, furnishing positions, camera viewpoint, existing wear | Sun height/direction, warm-cool balance, shadow length, brightness outside windows, artificial lights on/off and light hierarchy |
| Weather | Same location, main layout, unaffected objects | Rain streaks, rain traces on glass, wet-ground reflections, snow accumulation positions, near-far fog layers; surface changes match materials |
| Camera position/focal length | World structure, actual object positions, time of day and weather, world light sources | Framing range, perspective and occlusion relationships, depth of field; changing angle must not become changing location |
| Explicit story state | Still-recognizable spatial skeleton and continuity cues | Only confirmed repairs, damage, decoration, arrangement, etc., with the reason and applicable scenes stated |

The v1.1.8 SOP automatically extracts time-of-day changes at the same location by default; weather, camera position, damage, etc. are added to an independent design scope only after the user explicitly needs them. Having these methods in the knowledge file does not mean the process expands automatically. Variants follow the parent scene's presentation: a single image for ordinary scenes, the four-direction setup for Chinese-style cyber; all four directions change the confirmed state together, and one cell cannot be day while another is night.

Day to night cannot just swap the sky: natural light weakens, street or indoor lights become the key light again, and reflections and shadows change accordingly. Clear to rain cannot just add rain streaks: the ground becomes wet, water clings to glass, and the air and window light change. When changing viewpoint, keep light sources in their world positions and recalculate the direction of illumination in the frame.

## Props: structure, material, and story state

### Deciding whether to list separately and how to present

Create a prop asset only when it has an independent narrative or visual role; generic background furnishings can stay with the scene. State purpose, shape, size relationships, structural connections, primary and secondary materials, and state; do not replace checkable information with "exquisite prop".

| Category | Key identifying information |
|---|---|
| Communication/electronic devices | Body outline, screen and buttons, ports, case, power state, and necessary interface |
| Food and drink vessels | Rim, handle, capacity, material, contents, and any steam or residue required by the story |
| Office/study items | Cover, binding, page edges, pen clip, ID badge, etc.; text is designed only as the story requires |
| Travel/everyday carry items | Key tooth profile, umbrella ribs and canopy, bag structure, shoulder strap, card edges |
| Accessories/tokens | Patterns, inlays, clasps, engravings, unique chips, and why they are recognizable |
| Home/health items | Container, opening, material, structure required by the way it is used; do not invent real personal information |
| Traditional/fantasy objects | Period craft, materials such as wood, metal, jade, and ceramic, form, and explicit special mechanisms or effects |

Most styles can use a 2×2 presentation with front, side, back, and detail; the subject is complete, proportions consistent, and structures match across angles. If a single image is enough for recognition or the user has confirmed another method, choose as required. **Live-action urban film `realpeople_modern_city` defaults to a single still-life photograph**: gray seamless paper, light wood grain or an off-white surface, a real supporting surface and soft contact shadow, and no four-panel modeling layout.

A standalone prop image contains no people, hands, wearers, or usage actions; accessories can lie flat, and weapons or tools can rest safely. The background is simple, the prop is fully in frame, and surface details are not blurred away by depth of field. Write the asset name and purpose in the canvas description; the generator is not required to draw labels into the image.

### How materials express state

First determine whether the object is new, in daily use, long used, damaged, or sealed away, then choose specific marks. Aging and damage to the same material follow a causal order; do not give ceramic rust or paper metallic dents.

| Material | Normal texture | Signs of time or use | Readable damage or environmental change |
|---|---|---|---|
| Metal | Brushed, forged, or polished reflections, edge highlights | Polished contact areas, fine scratches, appropriate oxidation | Dents, bends, fractures, rust; rainwater beading or a water film |
| Jade/stone | Warm translucency or stone veining, differences in polish | Hand-polished patina, worn corners | Cracks, chips, flaking, retaining the original veining identity |
| Glass | Transparency, edge refraction, true reflections | Fingerprints, water stains, shallow scratches | Crack lines, shattering, missing pieces; condensation from humidity |
| Ceramic | Soft glaze sheen, distinction between body and glaze | Wear at rim and base, subtle crazing | Chips, cracks, shards, exposed body |
| Wood | Grain, difference between lacquered and bare wood | Patina, worn finish, darker color | Splits, fractures, insect damage, or burn marks, chosen per the story |
| Paper | Fibers, creases, light-absorbing surface | Frayed page edges, yellowing, signs of repeated reading | Tears, missing corners, water wrinkles, ink bleeding |
| Fabric | Weave, nap, drape, and strain folds | Fading, pilling, thinning at stress points | Tears, loose threads, holes, wet cling, or local stains |
| Leather | Grain, suppleness or hardness, stitching, edge paint | Crease lines, patina, worn edges | Cracking, punctures, surface peeling, with hardware changing separately |
| Plastic/electronic panels | Injection mold lines, matte or gloss finish, screen reflections | Fine scratches, fading, polished key areas | Chipped edges, cracks, deformation, cracked screens, leaks, or display faults |

These physical marks must be translated into the chosen medium: cel animation uses lines and color areas, flat design uses simple symbols, 3D shows surfaces and reflections, clay retains handmade marks, and live-action realism describes material behavior visible to the camera. Do not add realistic fiber textures to flat props.

Prop variants preserve the original outline, core patterns, and structural anchors, as well as the presentation camera position, background, and light source. State changes must be recognizable at a glance and traceable to a cause. Key fragments retain recognizable parts; "treasured" can be expressed through wrapping and repeated opening and closing marks, and "beloved and carried close" through a specific polished spot, without adding the owner's hands. A brand-new state and heavy wear are mutually exclusive; a lamp or screen glowing normally must also be distinguished from baseless magical energy.

The SOP does not automatically extract prop derivatives; use these methods only for additional state requirements the user explicitly asks for, and confirm the scope separately.

## Prompt templates ready to fill in

Fill confirmed content inside the square brackets and delete inapplicable items; the following are semantic templates and do not require the current tool to have fields with the same names. References must be bound to actual image inputs; merely writing "reference path X" does not constitute a reference image. Dedicated reference markers are used only when the chosen model and current tools actually support them.

### Base character

```text
[所选画风与媒介]的角色设定资料，[角色名/身份/年龄阶段]。
核心辨识：[头脸轮廓、五官组合、发际线、发型及少量独特特征]；[已确认体型与自然站姿]。
穿着[完整基础服装与鞋，形制、颜色、材质]，表情中性自然。
同一画面依次为面部近景、正面全身、侧面全身、背面全身；面部清楚，三个全身头脚完整。
四角度是同一人物、同一发型、同一服装与站姿，侧背结构互相对应。
[简洁背景]，[符合媒介的展示光照]；不加入剧情环境或手持道具，不加标签叠字。
```

A character derivative replaces the opening with "以已绑定的父图作为身份参考" ("use the bound parent image as the identity reference"), writes each item as "不变：[脸/体型/发色/站姿]；仅改变：[妆容/发型/内搭/主服/鞋/配饰]" ("unchanged: [face/physique/hair color/stance]; only change: [makeup/hairstyle/inner layer/main garment/shoes/accessories]"), then reuses the view specification. Do not change every layer at once.

### Base scenes and scene variants

Below is the single-image scene template; Chinese-style cyber uses the four-direction template that follows, and "single image / no multi-view montage" must not be mixed with the four-cell requirement.

```text
[所选画风与媒介]，[地点名称与功能]，单幅空间主视图，[时代地域]，[时段/季节/天气]。
空间骨架：[入口、窗、通道与主体区域的位置]；固定陈设：[主要物件及相对位置]。
前景[框架/遮挡]，中景[主要活动区]，后景[空间延伸]，主体结构清楚。
主光来自[真实位置与来源]，[软硬与冷暖]；[辅光、反射和阴影]。
[材料与必要的使用痕迹]；无人、无人影或人体轮廓，不拼成多视图，不加画外叠字。
```

Chinese-style cyber template:

```text
国风赛博三维场景四方向设定，[地点功能、时代地域、中式结构与技术系统]，[统一时段/季节/天气]。
固定中心点[位置]与视点高度[已确认高度]，仅旋转观察方向；同一画面2×2：左上前方0°、右上右方90°、左下后方180°、右下左方270°。
空间骨架[门窗、通道、建筑和陈设在世界中的相对位置]；四向边界与固定地标能够对应，不改变中心点或独立缩放某一格。
主光[世界位置与来源]，赛博装置[固定位置及发光状态]，各视角的受光、投影和反射服从同一组光源。
[PBR材质、中式形制、具体科技部件与必要使用痕迹]；四向季节天气一致，无人物、人影、人体或动物轮廓，不加画外标签水印。
```

A four-direction variant uses the bound parent image as reference, locks the four-direction layout, center point, height, and positions of buildings and installations, then states the confirmed changes such as time of day or weather that occur across all directions together; a state change is not a new location.

Example scene variant: using the bound "庭院·日景" (courtyard, day) parent image as reference, keep the courtyard gate, corridor columns, stone table, and vegetation positions and the same camera position, and change only to night; skylight dims into cool blue ambient light, the two established lanterns beside the gate light up, and warm shadows from the stone table and ground follow the lantern positions; it is still the same empty courtyard. If rain has not been confirmed, do not add wet-ground reflections.

### Base props and prop variants

```text
[所选画风与媒介]，[道具名/类型]独立静物，[用途对应的结构]，[形状与尺寸关系]。
[主辅材质、颜色、核心纹样、工艺]，当前状态[已确认状态与具体可见痕迹]。
[已确认的单视图或正侧背加细节布局]，结构对应、完整入画，无人、无手、无佩戴或握持动作。
[背景与承载方式]，[符合媒介的光照及投影]，关键细节清楚，不加标签水印。
```

Example prop variant: using the bound "旧信封" (old envelope) parent image as reference, keep the paper color, seal, crease positions, and the same still-life camera position, and change only to after being caught in the rain; parts of the paper darken from absorbed water, the edges curl slightly, existing ink marks bleed faintly, and legible letterforms and the seal structure remain; do not add tears, burns, or new text.

### Choosing negative constraints

First exclude content that directly conflicts with the current task, then add a small number of defect terms that carry real risk. Do not paste an entire block of old negative terms.

| Task | Applicable direction of constraints | Do not add mechanically |
|---|---|---|
| Character design | Different people collaged, face drift, missing views, cropped head or feet, wrong limbs, clothing changing across views | Blanket bans on centering/studio shots, or requiring all characters to share height and skin tone |
| Scene assets | People, human shadows, structural deformation, light without a source, large text covering the space; the single-image branch additionally excludes multi-view collage | Banning the confirmed four-direction reference for Chinese-style cyber, or banning street signs, letters, and indoor equipment the story needs |
| Standalone props | Hands/people, floating structures, inconsistent views, unfounded material changes | Banning screens or lamps that genuinely glow, or requiring a brand-new and worn state at the same time |
| Art style | Photo/3D/2D terms that contradict the chosen medium, specific to that branch | Adding "no cel animation" to cel animation, or blanket-banning grain from live-action film |

When the model does not support separate negative prompts, write necessary requirements as positive visible conditions, for example "four angles of the same person, head and feet complete, simple background, consistent clothing". For resolution and ratio, use confirmed and supported actual parameters; the text "4K/8K" is not the actual output size.

## Pre-generation and read-back acceptance

Before generation, verify that the design card, prompt, reference images, and parameters are the same version; reuse the confirmed scope and do not add unauthorized batches. Distinguish design drafts, queued, generating, candidates, and adopted; do not skip confirmation points in the main process.

- Characters: clearly distinct from other characters, the face and front/side/back are the same person, clothes and shoes are complete, and age, physique, and skin/hair identification points have not been altered without authorization; live-action, clay, flat, and other materials each hold up.
- Scenes: the location layout is readable and continuous, with no human shadows quietly added; light sources can be explained, space and materials match the style, and time-of-day/weather changes produce the correct knock-on effects. For Chinese-style cyber, also check the front/right/back/left arrangement, the same center point and height, landmark continuity across directions, and uniform state; do not accept only one cell.
- Props: outline, structure, and key patterns are recognizable, material and state are plausible, and there are no hands or holders; the single still life of live-action urban film has credible support and shadow.
- Variants: the confirmed parent image was actually used; only permitted items changed; invariants, state differences, and applicable episodes/scenes can all be read back.
- General: the prompt has no contradictory instructions, and real images are accessible; after looking at actual results, record problems and adoption conclusions, and do not substitute "the tool returned success" for visual acceptance.

Only after acceptance and the user's confirmation of adoption may the real image references be written into the asset master record and the affected episodes. Revisions target only failed items, keep confirmed images and candidates, and do not overwrite all assets by default.
