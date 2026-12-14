# Asset image prompt structure

Prompt templates and slots for asset images (character sheets, scene images, prop sheets) and the style confirmation image. This file covers only templates and slots, not which things should become assets.

## 1. General conventions

| Item | Rule |
|---|---|
| Style lines | Start the prompt with only the style lines under `## Art style` or `## 画风` that this image type needs ([style selection](#style-selection-by-image-type)), copied verbatim; never paste the whole block by default. When a file holds several images, every image repeats its own lines, and do not write "same as above" |
| Placeholders | `{…}` is required; for lines marked "fill only when there is a real reference", delete the entire line when there is no reference |
| References | `{{ref N}}`; write only references that actually exist |
| Generation parameters | Model, ratio, and resolution are set on the platform; choose reference mode according to actual capability |
| Text and annotations | Apart from actual text or patterns the story needs to keep, write no explanatory text, watermarks, or dimension annotations |
| Numbers in the image | Write phone numbers, license plates, house numbers, building numbers, and tracking numbers according to the story, in the same form as the asset table and script |
| Single-episode characters | Create images only for single-episode characters who appear in more than two segments; include the episode number in the name (for example "客户-第1集" [customer, episode 1]) and do not add them to the asset library |
| Length | One asset, one goal; about 150–300 Chinese characters |

### Style selection by image type

The style text is frozen one axis per line. Select lines by what this image must deliver; copy each line character for character and never trim inside a line. When the stored text is a paragraph, treat each sentence as a line. Match the line prefixes to the axis names in [determining the style](../../globalStyle.md) section 1; when there are no prefixes, match by content. This table is a selection key, not prompt text: take the lines from `AGENTS.md`, never from here.

| Image type | Style axes | Basis |
|---|---|---|
| Character reference sheet / front portrait close-up | Medium and craft, Realism, Shape and line, Body proportions, Palette, Material and texture, Finish, Boundary | Delivers identity and inherent material color; the sheet's light is fixed by `lighting/studio-neutral`, so the film's light axis would fight it ([asset design](../assetDesign.md) 4) |
| Scene main view | Medium and craft, Realism, Shape and line, Palette, Light and shadow, Material and texture, Space and composition, Information density, Finish, Boundary | Delivers space and base light; camera position and shot size are written in this prompt ([asset design](../assetDesign.md) 4) |
| Prop 2×2 | Medium and craft, Realism, Shape and line, Palette, Material and texture, Finish, Boundary | Product-photography light, so no light axis ([asset design](../assetDesign.md) 4) |
| Variant | The axes of its base type | A variant follows its asset template (section 6) |
| Retouch | None | The four-line template already names what stays; style text only makes the model resample (section 6) |
| Style confirmation image | All lines | It is the style sample itself ([determining the style](../../globalStyle.md) 8) |

For a type not listed, select the axes by what the image must deliver, using the Basis column as the rule; do not copy a whole row when only part of it applies. Do not fall back to the whole block.

When the stored text has no axis names, match each line to the axes by what it describes. When a stored style line covers more than one axis, keep the whole line: never cut a sentence down to a smaller axis.

## 2. Layout (default when creating new)

| Asset | Layout |
|---|---|
| Character | One horizontal reference sheet: head close-up, front full body, right-side 90° full body, back full body |
| Scene | One spatial main view: foreground, midground, background, wide 3/4 view |
| Prop | One 2×2 reference sheet: upper left front, upper right right side 90°, lower left back, lower right detail |

Prefer confirmed layouts and old images that are good enough. Multiple views always show the same subject, with structure, material, size relationships, and state consistent across angles.

## 3. Character reference sheet

```text
{按类型选取的画风文字}角色参考板，同一角色为{名称、身份或物种、年龄或生长阶段}。
外观锚点：{轮廓、体型、头部特征、表皮或毛发、配色、服装及必要识别物}。
同一画面横向排列：头部特写、正面完整全身、右侧90°完整全身、背面完整全身。
各视角身份与状态一致，全身尺度一致，完整保留{适用身体结构}，不裁切、不重叠。
{自然静态姿态}，中性表情，双手空着，{符合画风的简洁背景与均匀柔和的光照或平涂方式}，没有边缘光。
{有真实参考才填写：使用 {{ref N}} 的某身份与状态，仅改变哪些已确认内容，保留哪些部分。}
保留已确认服装、徽记等必要文字或图案；无剧情场景、额外角色、手持道具、动作过程、无关说明字、水印或尺寸标注。
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + identity | Style lines; name, identity or species, age or growth stage |
| 2 | Appearance anchors | Outline, build, head features, skin or fur, color scheme, clothing, necessary identifying objects |
| 3 | Layout | Four views arranged horizontally |
| 4 | Consistency | Consistent identity and state, consistent full-body scale, complete body structure, no cropping or overlap |
| 5 | Pose and background | Natural static pose, neutral expression, empty hands, background and lighting, no rim light |
| 6 | Reference (conditional) | `{{ref N}}` source, items changed, items preserved |
| 7 | Preserve and exclude | Preserve clothing and emblems; exclude story scene, extra characters, held props, explanatory text, watermark |

Layout constraints: the close-up keeps the complete head down to around the collarbone; the three full-body views keep the top of the head, body, limbs, and feet, without cropping the head, body, or feet; views do not occlude one another. When both a blank-expression and a smiling close-up are needed, produce a separate image and write "同一副牙齿与下颌" (the same teeth and jaw).

## 4. Scene main view

```text
{按类型选取的画风文字}场景主视图：{场景名、室内外、地理或建筑类型、时段与天气}。
前景{进入空间的元素}；中景{主要活动区与固定物件}；后景{边界及远处结构}。
空间关系：{出入口、通道、稳定地标及必要的相对位置}，保留{剧情所需活动空间}。
材质与视觉：{材质、配色、真实表面痕迹，及符合画风的光照或平涂方式}，一个主光源、一个投影方向。
单画面主视图，宽的 3/4 视角，{观察高度和方向}，结构清楚；无人物、人影、故事动物、剧情动作或标注。
{有真实参考才填写：使用 {{ref N}} 保持哪些布局和材质，仅改变哪个时段、状态或视角。}
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + scene | Style lines; scene name, interior or exterior, building type, time of day and weather |
| 2 | Foreground, midground, background | Foreground entering elements; midground activity area and fixed objects; background boundaries and distant structures |
| 3 | Spatial relationships | Entrances and exits, passages, stable landmarks, relative positions, activity space |
| 4 | Material and visuals | Materials, color scheme, surface marks, lighting or flat-fill method; one lighting logic |
| 5 | View | 3/4 view, observation height and direction; exclude people, human shadows, story animals, story actions, annotations |
| 6 | Reference (conditional) | Layout and materials kept from `{{ref N}}`; time of day, state, or viewpoint changed |

One image, one location; when a location is too wide, write "this image shows only this part of it". When a four-direction reference sheet is needed, follow the layout the user has confirmed.

## 5. Prop assets

```text
{按类型选取的画风文字}道具资产，唯一物件为{名称、形制、用途、材质、配色、尺寸关系与状态}。
关键结构：{功能部件、装饰、影响剧情识别的细节}。
展示方式：{默认2×2：左上正面、右上右侧90°、左下背面、右下局部细节；用户另有已确认版式时替换本项}。
各视角同一结构和状态，完整展示、不裁切，{中性背景与柔和均匀的光照，或符合画风的平涂}。
{有真实参考才填写：使用 {{ref N}} 保持哪些结构，仅改变哪个已确认状态。}
无人物、手部、额外物件和剧情背景；{需要保留的实际文字：精确文案 + 字体字重颜色，或写明"表面空白、无品牌"}，无无关标注或水印。
```

| No. | Slot | Content |
|---|---|---|
| 1 | Style + object | Style lines; name, form, purpose, material, color scheme, size relationships, state |
| 2 | Key structure | Functional parts, decoration, details that affect recognition |
| 3 | Presentation | Default 2×2; replace when the user has confirmed a layout |
| 4 | Consistency | Same structure and state, complete, uncropped, background and lighting |
| 5 | Reference (conditional) | Structure kept from `{{ref N}}`; state changed |
| 6 | Exclusions and text | No people, hands, extra objects, or story background; give exact text copy or write blank |

A detail close-up enlarges only structures that actually exist; the prop is placed on its own, without people, arms, or a holding pose.

## 6. Variants and retouching

A **variant** follows the corresponding asset template: use the actual image of the most recent state as `{{ref N}}`; put unchanged items in the preserved list, including still-valid injuries and damage from earlier; put the changed part, clothing, object, or state in the changed list. When the base image is missing, state "reference pending" and do not pretend to do image-to-image.

**Retouching** (change only one place) uses four lines:

```text
目标：{一句话}。
只改：{这一处，描述精确}。
严格保持：脸与身份、头发、痣与饰品位置、姿态、构图、服装道具、背景、光向、调色、颗粒。
只改{再写一遍这一处}，其余完全相同。
```

To change two or more places, or to change composition, identity, or shot size, go back to the corresponding template and rebuild the whole sheet.

## 7. Do not put in the body

| Content | Handling |
|---|---|
| Model, ratio, resolution | Platform settings |
| Performance, camera movement, dialogue | Belongs in the video prompt, not the asset image |
| Design reasoning, provenance | Keep in the asset table |
