# Prompt writing

Sentence-level rules for any generation prompt in S4 (video, asset images). How blocks are arranged and how tags are written follow the format rules of the model in use and are not covered here.

## 1. Two kinds of material: executable verbs and measurable facts

Put only two kinds of material in a sentence. Adjectives and nested clauses get averaged away by the model.

- **Verbs** use visible ones: stand, face, look, hold, walk, raise, touch, lean, breathe, drip, fall, slide, press, turn, open, close, enter, lean against.
- **Position and quantity** use checkable units: within 1 meter, left third of the frame, foreground / midground / background, hip height, eye height, 0:03, one step, two people, three visible people.
- **One action per sentence**; with three actions in one sentence, each comes out half done.
- **Turn psychology into visible behavior**: "she does not look at him, jaw tight", not "she is angry".
- **Each piece of information appears only once**; two facts cancel each other (the character both has their back to the door and faces the door), and the model can only choose one.
- Do not add "cinematic, atmospheric, premium, blockbuster texture" — it only makes the image muddier. For texture, write specific light, material, and grain.

**Fill a thin sentence using five items**: concrete nouns, measurable quantities, micro-events, material behavior, sound-light timing; hit at least three in each block. Adding only modifiers makes the sentence longer without changing the information.

## 2. Constants: pin once, paste verbatim

A constant = text that must be identical character for character across two or more prompts: style text, appearance description, spatial map, lighting contract, timbre, common lock sentences. In practice:

- **Each constant appears only once within one prompt**; when reused across shots or clips, the copy matches the source exactly.
- Do not write synonymous variants: mixing "fully matches the reference", "highly faithful", and "consistent with the reference" makes the model resample from new wording each time, and the face changes by the second shot.
- Style text goes only into asset image prompts; each prompt copies verbatim from `AGENTS.md` only the lines its image type needs ([asset image prompt structure](formatRules/assets.md)), not rewritten and not from memory. Never paste the whole block by default. Video prompts do not paste the style, because the style is brought in by the already-fixed reference images, and only the one video with no reference images at all pastes it.
- A constant is a function, not a spell: identity can be locked with a fixed lock sentence, or through the role sentence of each reference ("this provides only this face, not the camera position"). Either works; the function cannot be empty.

## 3. Context isolation: every prompt is a sealed file

The model has no prior context. When a word pointing to earlier text appears in the prompt, it brings in the people, objects, and location of that shot.

- Do not put in the body: **之前、再次、和刚才一样、继续、接上一镜、同上、如前所述** (before, again, same as just now, continue, continue from the previous shot, same as above, as previously stated). To continue, write the required state out in full.
- Attach only references that appear in this shot; every referenced item must appear in this shot; the same reference appears only once in the list (duplication makes generation refuse to start).
- Scene numbers, episode numbers, script headers, and revision notes stay in the working document and do not enter the body; if annotations are mixed into the body, the model will draw the editorial notes.
- Write the complete opening state for every clip: at second 0, where everyone is, which way they face, and what is in their hands.

## 4. Write positive states

**Do not write negative main clauses in descriptive body text.** A negative sentence does not tell the model what to do, and the concept it names is still retrieved — "no music" looks for music, and "no CG feel" brings CG in. Write "what should be seen":

| Don't write | Change to |
|---|---|
| 不要配乐 (no music) | 只有画内声：风、呼吸、鞋底踩碎石。 (Only diegetic sound: wind, breathing, gravel underfoot.) |
| 不要平光 (no flat light) | 单一硬光从左侧斜切；阴影边缘锐利，暗部不补光。 (A single hard light cuts in from the left; shadow edges are sharp, with no fill in the dark areas.) |
| 镜头不要动 (do not move the camera) | 机位停在原地，画面只带一点手持的细微晃动。 (The camera stays in place, with only a slight handheld tremor in the image.) |
| 不要字幕 (no subtitles) | 画面填满画幅，只有图像内容。 (The image fills the frame with image content only.) |
| 不要慢动作 (no slow motion) | 实时速度，动作该多快就多快。 (Real-time speed; the action is as fast as it should be.) |
| 不要多手指 (no extra fingers) | 画面里只有两只手，都属于同一个人，从同一只袖口伸出。 (There are only two hands in the image, both belonging to the same person, coming out of the same cuff.) |
| 不要变焦 (no zoom) | 景别收紧只靠机位物理前进。 (Tighten the shot size only by physically moving the camera forward.) |
| 不要 CG 感 (no CG feel) | 实拍质感：真实材质、真实磨损。 (Live-action texture: real materials, real wear.) |
| 不要光斑 (no light spots) | 每个光源都小而收在自己的范围内。 (Every light source is small and contained within its own area.) |
| 不要剪辑 (no editing) | 一个连续镜头，实时速度。 (One continuous shot, real-time speed.) |
| 不要眼泪 (no tears) | 眼表干涩，眼白哑光。 (The eye surface is dry, the whites matte.) |
| 不要现代物件 (no modern objects) | 每件物件都在九十年代中期以前：素面木器、黄铜、旧涂料。 (Every object predates the mid-1990s: plain wood, brass, old paint.) |

Use positive declarations to fix the count of countable items: "there are only two people in the image", "there is only one door".

## 5. Negatives: three forms, split by lane

Rewrite into positive sentences first; only what cannot be rewritten goes into negatives. Three forms, **use only one per film**:

| Form | When to use | How to write |
|---|---|---|
| No block (default) | The vast majority of shots | Write everything as positive sentences and count declarations |
| Local lock | There is already a positive sentence and only one known failure needs supplementing | The negative sentence follows its positive sentence, such as "the camera is fixed. No pan, no push, no zoom." |
| Named negative block | The same symptom repeats in three or more shots, or risks can be listed clearly (count, body part, light source, text) | Make it a separate block, put it at the very end, separate phrases with "·", and list only problems that actually occurred in this film |

- **The condition for opening a block is "the same symptom repeats in three or more shots"**. Fix a problem that appeared in only one shot with a positive sentence; pasting dozens of generic prohibitions at once means the model only reads the last screen.
- **Split by lane**: video body text should avoid negatives; asset images and retouching can name prohibitions ("do not change the face, do not smooth skin"). It is normal for one project to have two policies.
- Fixed lighting failures (flat light, beauty fill, studio key light, plastic highlights) go only in the constraint position, not in the descriptive lighting body.
- When the model has no separate negative parameter (such as MiniMax H3), write the negation as prose at the end of the description.

## 6. Easily mis-triggered words

These words have their own bias in the model; replace them before writing:

| Don't write | What the model will do | Change to |
|---|---|---|
| 柔、柔和、轻轻地（任何块，包括声音） (soft, gentle, softly; any block, including sound) | 柔光、柔焦、软影 (soft light, soft focus, soft shadows) | 低、轻、小、微弱 (low, light, small, faint) |
| 发光、光晕、星芒、光线拉丝 (glow, halo, starburst, light streaks) | 加辉光与光斑 (adds bloom and light spots) | 边缘光、高光点、锐利边缘 (rim light, highlight points, sharp edges) |
| 光束、耶稣光、丁达尔效应 (light beam, god rays, Tyndall effect) | 体积光柱 (volumetric light shafts) | 硬侧光穿过飘尘 (hard side light through floating dust) |
| 眼泪、泪光、眼眶湿 (tears, glistening tears, wet eyes) | 满脸泪水或亮晶晶的眼 (a face full of tears or sparkling eyes) | 眼表干涩，眼白哑光（真要哭，写泪的位置与数量） (dry eye surface, matte whites; if they really cry, write the position and amount of tears) |
| 瞄准、准星、视线（和眼睛同句） (aim, crosshair, line of sight, in the same sentence as the eyes) | 眼睛上长出光学镜 (an optical scope grows on the eye) | 沿枪管上沿指向 (point along the top edge of the barrel) |
| 剧烈摇晃、大角度倾斜、死死盯住 (violent shaking, large tilt, staring hard) | 失控的抖动或夸张表演 (uncontrolled shaking or exaggerated performance) | 给数值："画面永久倾斜 6°，保持到最后一帧" (give a value: "the frame is permanently tilted 6°, held to the last frame") |
| 插画、动漫、游戏 CG、3D、厚涂（写实片里） (illustration, anime, game CG, 3D, impasto, in a realistic film) | 推向插画质感 (pushes toward an illustration texture) | 实拍照片、真实材质、真实磨损 (live-action photograph, real materials, real wear) |
| 影楼、柔光箱、轮廓光（写实片里） (photo studio, softbox, rim light, in a realistic film) | 把棚拍器材和边缘光画进去 (draws studio equipment and edge light into the image) | 中性灰背景，柔和的定向光 (neutral gray background, soft directional light) |
| 淡入淡出、叠化、渐隐、转场特效 (fade in/out, dissolve, fade out, transition effects) | 加转场 (adds a transition) | 硬切 (hard cut) |
| 颜色名（黑白片里） (color names, in a black-and-white film) | 染色 (tints the image) | 中性黑、漂白高光 (neutral black, bleached highlights) |
| 一句中文夹一整句英文 (one Chinese sentence with a whole English sentence inside) | 语言混乱 (language confusion) | 只保留模型要求的固定英文语法，其余单语 (keep only the fixed English syntax the model requires; otherwise use a single language) |

## 7. Length

Length depends on whether the information items are sufficient, not on padding to a word count:

- Image prompts are short: one asset, one goal, about 150–300 Chinese characters. The longer it gets, the more the instructions are diluted.
- Video prompts are long: space, light, performance, and sound all need to be written. Chinese multi-shot clips of 30 seconds commonly run 3,000–5,000 characters; a single-shot clip commonly runs 2,000–3,000 characters. Significantly less than this usually means one block was written as a single line.
- Methodologically there is no upper limit, but when the platform has a prompt character limit, the platform wins; check before starting. When over, delete optional details first, not the opening state, action, or light. Do not pad: writing Chinese to match the character count of an English prompt only stuffs in adjectives while the information items are still missing.
- When the model has a hard character limit (such as MiniMax H3), the model's limit wins.
- Write one full paragraph for the action timeline of each shot (commonly 200–400 Chinese characters): lock the camera position and composition at the start of the paragraph, include 2–5 visible micro-events within it, and put each cut on its own line. Do not split sentences one by one by time slice, which produces a running account where "the action is right, the camera drifts, and the light never changes".

The quality ending is only one line and does not replace the description of camera, light, and physics: "the image is clear and sharp, colors are natural, the image is stable."

## 8. Scan before delivery

- [ ] The asset image prompt carries exactly the style lines its type needs ([asset image prompt structure](formatRules/assets.md)), copied verbatim from `AGENTS.md`; the video prompt does not paste the style (except the one with no reference images at all)
- [ ] Each constant appears only once and matches the source character for character
- [ ] No context words (之前、再次、接上一镜、同上 — before, again, continue from the previous shot, same as above)
- [ ] The descriptive body has no negative main clauses; negatives use only one form
- [ ] No mis-triggering words from section 6
- [ ] Every reference appears in this shot, and only once
- [ ] Cuts are written as absolute seconds, with no "then" or "next"
- [ ] Numbers, positions, and distances can all be checked in the final cut
