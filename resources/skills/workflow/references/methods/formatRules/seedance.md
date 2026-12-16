# Seedance prompt structure

The format of a Seedance video prompt: block order, labels, reference binding, shot markers, lock sentences, capacity and multi-segment joining. This document covers format only, not how each shot's picture is decided.

Inside Openflow `canvases/<canvas>/nodes/*.xml`, always write `@{...}` semantic references in `<prompt>` (never hand-write `{{ref N}}`); Openflow compiles them to the `{{ref N}}` markers shown in the compiled prompt. For multi-segment long takes beyond 15 seconds, clean handover frames and brick-by-brick continuity, read [long-video-chaining](../../../../long-video-chaining/SKILL.md).

## 1. Writing conventions

| Part | Rule |
|---|---|
| Body language | Chinese |
| Block labels | Chinese wrapped in 【】: `【场景背景】` (Scene background); consistent throughout. If the project already has an English template, English labels may be kept, but one film uses only one kind |
| Style | Not written. The visual style comes in through reference images (asset images are already produced to the style and fixed); only when this clip has no reference images at all, add a `【画风】` (Style) block at the very front, with the body being the style text from `AGENTS.md` verbatim, not counted among the 13 blocks below |
| Dialogue, lyrics, on-screen text | Keep the original language and text; do not translate |
| Numbers, times, ratios | Write them as they are: `47°`, `0:00–0:03`, `2.39:1` |
| Generation parameters | Resolution and model are set on the platform and do not go into the body |

## 2. Block order (13 blocks)

Write the 13 blocks in order and delete any block that does not apply entirely, leaving no empty heading. The order encodes four layers: first establish identity (who, where, how it is shot), then write optics and body (how it is seen, moves and is lit), then simulation (physics and sound), and finally enforcement (locks and constraints).

| # | Block | What to write | When it may be omitted |
|---|---|---|---|
| 1 | 场景背景 (Scene background) | Two sentences: what happens + what this clip must deliver | Never omit |
| 2 | 激活参考 (Active references) | Reference summary + per-image responsibilities (see 4) | Omit when there are no references |
| 3 | 拍摄模式 (Shooting mode) | How many shots, at which second the cuts fall, total duration; aspect ratio see below | Never omit |
| 4 | 空间地理 (Spatial geography) | The nine map items: camera position, facing, foreground/midground/background, landmarks, character positions, paths, light direction | May be abbreviated in a single closed space with no blocking |
| 5 | 开场状态 (Opening state) | One paragraph per shot: each person's position, facing (which side of frame the face and torso point to; which way a directional object such as a car or door faces), what is in their hands, centre of gravity; the in-position lock "all subjects are in position; no one else enters frame afterwards" | Never omit |
| 6 | 光学镜头 (Optical lens) | Per shot: viewing angle + camera distance + visible result + lens lock | Omit when there is no lens-language requirement |
| 7 | 风格 (Style) | Values specific to this clip: colour ratio, texture of this scene; do not restate the style, and do not write what the reference images already carry | Omit when the reference images already cover it |
| 8 | 运镜 (Camera movement) | Movement per shot (one main axis per shot), or "camera fixed" | Never omit |
| 9 | 动作时间轴 (Action timeline) | One paragraph per shot: lock the camera position at the start, 2–5 micro-events with seconds inside, cut points on their own line | Never omit |
| 10 | 光照 (Lighting) | Eight items: key light source, direction, which side of the light the camera is on, lit and shadowed sides of the subject, background brightness, exposure priority, allowed highlights, light-to-dark ratio | Never omit |
| 11 | 物理 (Physics) | One behaviour sentence per material: write wet and dry separately; contact points, weight and consequences wait for the next shot | May be omitted for a still-life insert |
| 12 | 音频 (Audio) | Room tone + sound events with seconds + distance layers + ending | Never omit (write on-location sound even when there is no sound) |
| 13 | 正向锁定 (Positive locks) | Failure prevention for this clip, 10–20 short sentences separated by `·` | Never omit; see 6 and 7 |

**Whether to write the aspect ratio**: write it into the shooting mode only when you can guarantee this line always matches the platform's output parameters (make it a project constant and change it together with the platform settings); if you cannot guarantee it, delete it — a wrong ratio is worse than none.

## 3. Conditional blocks

Insert as the shot needs; if not needed, do not write:

| Conditional block | When to add it | Where to insert it |
|---|---|---|
| Who is who | Two characters look alike and are easily swapped | Before the opening state |
| Performance task | There are living people in frame: goal / obstacle / tactic / subtext | After the opening state |
| Dialogue | Someone speaks: who, time window, original text, voice block, who stays silent | After the action timeline (or merge the dialogue cue into the action timeline) |
| Facial detail | Eyes, blinks, micro-expressions in a close-up | After the action timeline |
| Composition | Composition has hard requirements (symmetry, foreground occlusion, negative space) | After the optical lens block |
| Material | This clip has material or film texture that needs emphasis | Before physics |
| Continuity | Carries over clothing, injuries or prop states from the previous clip | Before the positive locks |
| One-take lock | A single shot with no cuts | After camera movement |
| Negative | Only when the same symptom repeats across three or more shots | At the very end of the whole prompt |

## 4. Reference binding

- Write `{{ref N}}` for every reference; images, videos and audio **share one numbering scheme**, numbered consecutively in binding order, and each number is used only once. Numbering starts from `{{ref 1}}` in every clip and does not reuse the numbers of the film-wide asset table.
- Summary line: `本段共 {N} 个参考：{{ref 1}} {是什么}、{{ref 2}} {是什么}。` ("This segment has {N} references: {{ref 1}} is {what}, {{ref 2}} is {what}.")
- Scope sentence (immediately after the summary line, written once): `图片与视频参考只控制身份、几何与外观，不控制构图、裁切、机位高度与角度。` ("Image and video references control only identity, geometry and appearance, not composition, cropping, camera height or angle.")
- Per-image responsibility, one to three sentences, stating what it owns and does not own:
  - Image: `{{ref N}}——{资产名}参考：只提供 {脸 / 建筑与材质 / 物件结构}；{机位与动作} 由提示词给出。` ("{{ref N}} — {asset name} reference: provides only {face / building and material / object structure}; {camera position and action} come from the prompt.")
  - Video: `{{ref N}}——{资产名}参考：只提供 {动作节奏 / 运镜}；其余由提示词给出。` ("{{ref N}} — {asset name} reference: provides only {action rhythm / camera movement}; everything else comes from the prompt.")
  - Audio: `{{ref N}}——{音频类型}：只提供 {音色 / 节拍}；画面动作与它对位，不反过来。` ("{{ref N}} — {audio type}: provides only {timbre / beat}; the picture action syncs to it, not the other way round.")
- For video and audio references, state the usage: `复制` (copy, i.e. reproduce as is) or `参考` (reference, i.e. take only the characteristics).
- Priority: identity > space and action > optics and light > style. A location reference does not override this shot's camera position, and a style reference does not override identity and light.

## 5. Shot markers, cut points and lens locks

| Element | How to write it |
|---|---|
| Shot number | `镜头 1 —`, `镜头 2 —` (Shot 1 —, Shot 2 —) |
| Duration and cut points | Absolute seconds: `0.0 秒 / 3.5 秒 / 6.5 秒处硬切` (hard cut at 0.0 s / 3.5 s / 6.5 s) |
| Cut types | Only six: hard cut, impact cut, match cut, insert cut, reverse cut, whip cut |
| Closing statement | `总时长约 {S} 秒。镜头数 {N}。剪切数 {M}。` (Total duration about {S} s. Shot count {N}. Cut count {M}.) |
| Writing quantities | Positions use frame percentages (`x36% / y64%`) or the rule of thirds; distances use metres; colour temperature uses K |

**Lens lock**: at the start of each shot write `镜头锁：约 X° 对角视角` (Lens lock: about X° diagonal field of view) and at the end `镜头检查：X° 保持，无漂移` (Lens check: X° held, no drift), with the same X in both places. A change of viewing angle happens only at a hard cut. **No push, pull or zoom within a shot**: to go wider, only move the camera backwards while keeping the same focal length; a push or pull wanted in shot design is here turned into "hard cut + moving the camera position forward or back", or is split into two generations.

Pick one lock by focal length and paste it verbatim:

| Lock | Sentence |
|---|---|
| Telephoto lock | `本镜全段锁定长焦，不换镜头、不漂移焦段。要更宽的画面，只把相机往后退，保持同一焦段；背景每一帧都保持压缩与化开。` (The whole shot stays on a telephoto lens: no lens change, no focal drift. For a wider picture, only move the camera backwards and keep the same focal length; every frame keeps the background compressed and softened.) |
| Wide-angle lock | `本镜全段锁定广角，任何部分都不变成长焦人像。环境始终围绕主体可见，相机始终贴近，保持广角的空间扩张与纵深。` (The whole shot stays wide-angle and no part turns into a telephoto portrait. The environment stays visible around the subject, the camera stays close, and the wide-angle spatial expansion and depth are kept.) |
| Standard lock | `自然人眼透视，平实中性，没有广角畸变，也没有长焦压缩。` (Natural human-eye perspective, plain and neutral, with no wide-angle distortion and no telephoto compression.) |
| Multi-shot lock | `全片同一颗镜头，约 X° 对角视角；段内与段间焦段不变。` (One lens for the whole film, about X° diagonal field of view; the focal length does not change within or between segments.) |

## 6. Identity locks and location locks

Identity locks come in four levels; choose only one per clip and do not stack them:

| Level | Used for | Sentence |
|---|---|---|
| 1 | Single shot, single reference | `与参考完全一致。` (Identical to the reference.) |
| 2 | Across shots, same shot size throughout | `与参考完全一致——这张脸属于参考。` (Identical to the reference — this face belongs to the reference.) |
| 3 | Across shots with changing shot size (back and forth between medium and close-up) | `与参考完全一致——这张脸属于参考，在每一个景别上都属于它。` (Identical to the reference — this face belongs to the reference, at every shot size.) |
| 4 | The camera position must also be locked (reverse shots, one-take), or the reference image's composition is stealing the scene | `与参考完全一致——参考只拥有这张脸，不拥有机位；机位另写，不从参考继承。` (Identical to the reference — the reference owns only this face, not the camera position; the camera position is written separately and is not inherited from the reference.) |

Within a sentence or two after a location reference, you must add: `机位角度不继承——场景图只提供"这个地方"，不提供相机。` (The camera angle is not inherited — the scene image provides only "this place", not the camera.) Without it, every shot looks cropped from the same location photo, with characters always facing the same way.

You may also skip the lock sentence and rely only on the per-image responsibility sentences in section 4 for the same function; choose one of the two and keep it consistent across the film.

## 7. Positive locks and the place of negatives

- Put positive locks at the end of the 13 blocks, 10–20 short sentences, each one a checkable fact: who is on which side, where the light source is, how many objects, how many people in frame.
- Write positive states: "the camera is always on the south side of the line between the two people", not "do not cross the axis".
- Do not open the negative block by default; open it only when the same symptom repeats across three or more shots, place it at the very end of the prompt, separate phrases with `·`, and list only problems that actually occurred in this film.
- Do not paste self-check prohibition lists, analyses or defect logs into the body.

## 8. Capacity (time-limited)

The table below gives starting values for writing and for calculating clip count; if the user or the platform UI gives different numbers, use the new ones.

| Item | Starting value |
|---|---|
| Duration per generation | Seedance 2.0 about 4–15 whole seconds; Seedance 2.5 about 4–30 whole seconds |
| Reference cap | As shown in the platform UI; reference video and audio each have their own duration limits |
| Reference count and mode | 1 image uses image-to-video, 2 use first/last frame, 3 or more use reference-to-video; some platforms can treat 1–2 images as references rather than first/last frames |
| Resolution | 480p / 720p / 1080p; start from the lowest tier per project preference |
| Prompt character cap | As shown in the platform UI; when over, trim by block: delete physics detail and optional conditional blocks first; never delete the opening state, action timeline, lighting or positive locks |
| Aspect ratio | 16:9, 9:16, 1:1, 4:3, 3:4, 21:9, adaptive |
| Audio | Generated in the same pass when the model supports it |

## 9. Multi-segment joining

When the finished film exceeds the per-generation cap, cut it into segments: clip count = ⌈total duration ÷ per-generation cap⌉.

- **By default, write** light direction, geometry and opening state separately for each segment, aligning them through prompts rather than chaining.
- Choose splice points at action pauses or cuts, not in the middle of movement.
- **Tail-frame chaining is conditional, not the default**: only when the split really does not join and the seam is a close shot, take the last frame of the previous segment as the first frame of the next; at a wide-shot seam chaining gains little, so rewrite light direction and geometry instead. Ask the user before using it. For multi-segment long takes, clean handover frames, image-gen re-anchoring, and `sequence` vs `first-frame` wiring, follow [long-video-chaining](../../../../long-video-chaining/SKILL.md).
- When an asset board or an image is used directly as the first frame, image-to-video often outputs at the source image's ratio and does not guarantee 9:16 or 16:9. To fix the aspect ratio, first extend the canvas to the target ratio and then generate, or switch to first/last-frame mode and state the aspect ratio.

## 10. What does not go into the body

| Content | Where it goes |
|---|---|
| Analysis, goals, platform notes, defect logs, revision notes | Working draft |
| Resolution, model | Platform settings |
| Scene numbers, episode numbers, script header | Working document |
| Self-check list | Do not paste into the finished prompt |

## 11. When the project already has a custom block order

If the project already has its own block names and count (for example a template built up by the user or team), write by the project's block order: **replace all 13 blocks, mixing nothing and mapping nothing across the two**; blocks may be deleted but the order stays. Note at the top of the draft "this project uses its own block order". The general 13 blocks serve only as a completeness check.

## 12. Skeleton example

One clip from a vertical short drama: two shots, 10 seconds. The example demonstrates format only and is not a fixed template; square brackets are content to replace per project.

```text
【场景背景】深夜单元楼下，老陈把信封交给小周。这一条要交付：小周发现信封里的钱不够。

【激活参考】本段共 3 个参考：{{ref 1}} 老陈、{{ref 2}} 小周、{{ref 3}} 单元楼下。图片与视频参考只控制身份、几何与外观，不控制构图、裁切、机位高度与角度。
{{ref 1}}——老陈参考：只提供脸、发型、体型与服装；机位与动作由提示词给出。
{{ref 2}}——小周参考：只提供脸、发型、体型与服装；机位与动作由提示词给出。
{{ref 3}}——单元楼下参考：只提供建筑、地面与路灯的位置；机位角度不继承——场景图只提供"这个地方"，不提供相机。

【拍摄模式】2 镜。0.0 秒开始，5.0 秒处硬切，总长 10 秒。

【空间地理】方位以画面为准。单元门在画面右侧，门边一盏路灯。老陈背对单元门站在路灯下；小周在他正对面，相距 1 米。相机在两人连线的南侧，始终在这一侧。路灯在老陈身后右上方，影子朝画面左前方。

【开场状态】镜头 1：老陈在画面右三分之一，躯干朝向小周，右手捏着信封举在胸前；小周在画面左三分之一，双手插在外套口袋里，眼睛看着信封。镜头 2：小周在画面中央偏左，双手拿着拆开的信封，低头看封口。所有主体已就位，之后不再有人入画。

【光学镜头】镜头 1：镜头锁：约 47° 对角视角，相机距两人 4 米，两人全身入画，自然人眼透视。镜头检查：47° 保持，无漂移。镜头 2：镜头锁：约 29° 对角视角，相机距小周 5 米，胸口以上，背景路灯化开。镜头检查：29° 保持，无漂移。

【风格】本条色比：六成钠灯暖橙，三成夜色深蓝，一成信封的白。

【运镜】镜头 1：机位停在原地，画面带一点手持的细微晃动。镜头 2：机位固定。

【动作时间轴】
镜头 1 —（0.0–5.0 秒）机位与构图锁定。0.5 秒 老陈把信封往前递；1.5 秒 小周抽出右手接住，指尖捏住信封一角；2.8 秒 小周用拇指拨开封口往里看；3.6 秒 老陈把手收回口袋，视线移向单元门；4.5 秒 小周的手停住。
5.0 秒硬切，切在小周手停住、还没抬头的那一帧。
镜头 2 —（5.0–10.0 秒）机位与构图锁定。5.5 秒 小周的拇指在钞票边缘数了一下；6.0 秒 小周抬眼看向画外右侧的老陈；7.5 秒 她把信封折回去，手指压着折痕；9.0 秒 她的视线落回信封。

【台词】小周（6.2–7.2 秒，画面中央偏左）："就这些？"老陈在画外，嘴唇闭合、保持安静。

【光照】主光源：老陈身后右上方一盏钠灯路灯，约 2000K。方向：从画面右后上方斜照，影子朝左前方。相机在暗侧。主体明暗面：两人脸的右侧受光，左侧沉进阴影。背景：单元楼墙面压暗到只剩轮廓。曝光优先：按路灯下的亮区曝光，允许脸的暗侧进深阴影。明暗约 4:1。允许的高光：信封边缘、小周眼中一点、电动车把手的金属边。

【物理】信封纸偏软，被捏住的一角微微弯折，松手后慢慢回弹。外套是干的厚棉布，抬手时袖口褶皱堆在肘弯。钞票边缘被拇指拨动时轻轻翻起再落下。

【音频】底噪：远处马路的车流低频，路灯电流轻响。1.2 秒 信封纸摩擦；2.9 秒 封口被拨开的轻响；6.2 秒 台词；8.5 秒 远处一声车喇叭。远近：远处车流，中景衣料，贴身呼吸。除写好的台词外全部为现场同期声，音乐后期添加。

【正向锁定】老陈始终在画面右侧，小周始终在左侧 · 机位始终在两人连线南侧 · 路灯始终在老陈身后右上方 · 信封只有一个 · 画面里只有两个人 · 小周说话时老陈嘴唇闭合 · 两镜同一夜晚同一光向。

总时长约 10 秒。镜头数 2。剪切数 1。
```

## 13. Pre-handover self-check

Check item by item before handing over each prompt. Report the results in the reply, one item per line, with the basis for each (for example "reference numbering: 1–3 consecutive in this clip, summary line consistent with the body"); write "not checked" when unsure, do not write a vague "all passed", and do not merge it into one paragraph; do not paste it into the prompt body. Write one "opening | first beat" line per shot, for example:

```
镜头 1｜开场：他跨坐车上，脸朝画面左，手机贴在右耳｜第一拍 0.6 秒：手机从耳边放下
镜头 2｜开场：手机已扣在左腿上｜第一拍 4.5 秒：他抬头看向画面右（手机不再动）
```

- [ ] The complete prompt text is saved: as a shot-card note node on the canvas, or as a working-draft file in the project directory; not only in the conversation
- [ ] When one file holds several clips, each is a complete text that can be used on its own: do not write "same as the previous clip", "same responsibilities" or "same place as the previous clip"
- [ ] There is no 【画风】 (style) block and the body does not restate the style (the reference images already carry it); add a 【画风】 block only when this clip has no reference images at all, and it must match `## 画风` in `AGENTS.md` character for character (read AGENTS.md this turn before comparing)
- [ ] The body has no negative main clauses; the negative block opens only when the same symptom repeats across three or more shots
- [ ] Write one "opening | first beat" comparison line per shot: the opening is the state before the action starts, and the first beat is the first change starting from that state; an action already completed in the opening (the phone already resting on the leg) is not performed again in the timeline
- [ ] Dialogue matches the script character for character, covering exactly the dialogue this clip should cover, no more and no less; do not add dialogue that is not in the script
- [ ] The time window for each line is enough to say it: characters ÷ seconds in the window is no more than 5 (35 characters need at least 7 seconds); calculate it line by line and write it into the self-check, and when over, split the line, split the shot or lengthen it
- [ ] Frame positions (left, right, centre) and facings (which way the face, torso or vehicle front points) written in the positive locks, dialogue lines and action timeline agree with each other; a state written as "always" in the locks does not change in the timeline; after "no one else enters frame afterwards" no person or vehicle enters; an action in the timeline (standing up, taking the phone down) has a source in the opening state or the previous beat
- [ ] Perform only the action within this clip's storyboard range: what the previous clip already finished is not done again, and the next clip's action is not brought forward
- [ ] Check once by which side the camera is on: a person facing away from the camera has no visible face, so do not write light or expression on their face; people and animals present in the previous clip are either in frame here or their whereabouts are stated; the same object cannot be both "not touched" and pressed or pushed; one hand holds one thing at a time
- [ ] 【开场状态】 (opening state) has one paragraph per shot, and the number of paragraphs equals the number of shots in the action timeline
- [ ] Only one person speaks in a shot; for a two-person conversation, split the shots, or write the dialogue cues in order and state that the silent person's lips are closed
- [ ] Reference numbering in this clip runs consecutively from 1 with no gaps, and the numbering in the summary line, responsibility sentences and body agrees; a reference whose image does not exist yet is written in the summary line as "`{{ref N}}` 待补：{资产名}" (to be supplied: {asset name}) and is not treated as already bound
- [ ] The shot seconds add up to this clip's duration; the duration is a whole number of seconds and falls within the chosen model's per-generation range
