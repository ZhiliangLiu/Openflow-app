---
name: video-prompting
description: 'Model-specific video prompt syntax and structural constraints for Seedance and MiniMax H3 generation nodes.'
metadata:
  version: "2.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Rule sources

The format rules have one owner each. Read the matching file before writing and do not keep a second summary in this skill:

| Model | Rule file | Covers |
|---|---|---|
| Seedance | [seedance.md](../workflow/references/methods/formatRules/seedance.md) | 13-block order, reference binding, shot markers, lens locks, capacity, multi-segment joining |
| MiniMax H3 | [minimaxH3.md](../workflow/references/methods/formatRules/minimaxH3.md) | Three-key and six-key structures, shot markers, tags, dialogue and lip sync, retention words, fixed sentences |

Use one format per film; read the matching rule file before writing. The [H3 conversion table](../workflow/references/methods/formatRules/minimaxH3.md#1-when-to-choose-h3) covers what a switch loses.

**Inside Openflow `canvases/<canvas>/nodes/*.xml`, always write `@{...}` semantic references in `<prompt>` and `<inputs>`**; never hand-write model-native tokens in the XML source. The compiler renders `@{...}` automatically: Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Qwen Image 2.1 `<imageN>`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. The worked examples below show the compiled model-facing text; Preview Compilation in the Inspector shows the exact translated prompt.

For continuous shots over 15s or multi-segment long takes, read [long-video-chaining](../long-video-chaining/SKILL.md) for handover frames, model FL2V vs R2V physics, and `sequence` vs `first-frame` wiring.

## Worked example: one shot in both formats

The same five-second shot — a woman reads a letter under a doorway awning in the rain, then looks up, no dialogue — written completely in each format. Replace the identifiers and reference numbers with the project's real ones.

### Seedance

```text
【场景背景】雨夜，小周站在单元楼门口的雨棚下拆信。这一条要交付：她读完信末，抬头看向画外。

【激活参考】本段共 2 个参考：{{ref 1}} 小周、{{ref 2}} 单元楼门口。图片与视频参考只控制身份、几何与外观，不控制构图、裁切、机位高度与角度。
{{ref 1}}——小周参考：只提供脸、发型、体型与深灰外套；机位与动作由提示词给出。
{{ref 2}}——单元楼门口参考：只提供雨棚、门框、台阶与路灯位置；机位角度不继承——场景图只提供"这个地方"，不提供相机。

【拍摄模式】1 镜。0.0 秒开始，总长 5 秒。

【空间地理】前景是画面下缘的三级台阶，中景是小周，后景是关闭的单元门与墙面。门框在画面左侧，雨棚从画面上缘压下来。小周站在雨棚内侧偏右，面对画面左侧，没有走位。相机在雨棚外侧偏右，正对小周。路灯在小周左后方，影子落在她的右脚边。

【开场状态】镜头 1：小周在画面中央偏右，身体朝画面左侧，双手拿着一封已经拆开的信，拇指压着信封口。所有主体已就位，之后不再有人入画。

【光学镜头】镜头锁：约 29° 对角视角，相机距小周 2 米，胸口以上，背景门框轻微化开。镜头检查：29° 保持，无漂移。

【运镜】机位固定。

【动作时间轴】
镜头 1 —（0.0–5.0 秒）机位与构图锁定。0.6 秒 小周用右手抽出信纸；1.8 秒 信纸展开到胸口高度，她的视线从上往下扫；3.4 秒 她读到信末，拇指停住；4.2 秒 她抬头看向画面左前方的画外，雨滴从雨棚边缘落下。

【光照】主光源：小周左后方的钠灯路灯，约 2200K。方向：从左后方斜照，脸的右侧受光、左侧进阴影，雨棚下方压暗。相机在暗侧。背景：单元门与墙面只剩轮廓。曝光优先：按信纸的亮面曝光，允许信纸边缘过曝一点。允许的高光：信纸边缘、雨棚下沿的一线反光、小周眼中一点。明暗约 3:1。

【物理】信纸偏薄，抽出时边缘轻颤，展开后中间有一道折痕；雨滴打在雨棚上溅起细小水花，落在外套肩头是干的。手指捏住信纸时纸面微微凹陷。

【音频】底噪：雨落在雨棚上的连续中频，远处车流低频。0.6 秒 信纸摩擦；3.4 秒 拇指压住纸面的轻响；4.2 秒 雨声不变。远近：雨棚近距离，车流远距离。除现场同期声外没有音乐，也没有台词；结尾保持雨声。

【正向锁定】小周始终在画面中央偏右 · 门框始终在画面左侧 · 路灯始终在小周左后方 · 相机始终在雨棚外侧偏右 · 信只有一封 · 画面里只有小周一个人 · 外套肩头始终是干的 · 雨滴只从雨棚边缘落下 · 信纸始终是白色 · 机位全程固定 · 抬头方向始终是画面左前方 · 光照方向前后一致。

总时长约 5 秒。镜头数 1。剪切数 0。
```

### MiniMax H3

```text
subject_definitions:
<Subject 1> 小周，from <Picture 1>, preserve 脸型、黑色短发、体型比例和深灰外套。
<Subject 2> 单元楼门口，from <Picture 2>, preserve 雨棚、门框、三级台阶和路灯位置；不提供机位角度和构图。

summary:
reference generation: 同一个角色在同一个门口，单一固定镜头，只有雨声，没有台词。

retention_analysis:
<Subject 1>: fully_preserved — 脸、发型、体型和深灰外套在每一帧都保持不变。
<Subject 2>: weak_reference — 只保留雨棚、门框、台阶和路灯的位置；机位高度、角度和构图以 detailed_description 为准。

detailed_description:
[Shot 1] Static Shot，固定机位，平视，约 29° 对角视角，相机在小周正前方 2 米、略偏雨棚外侧，胸口以上中近景。小周站在雨棚内侧、画面中央偏右，躯干朝画面左侧，双手在胸口高度拿着一封拆开的信。门框在画面左侧，雨棚边缘横过画面上缘，台阶在画面下缘；路灯在她左后方，从左后方照亮她的右侧脸。她身后是关闭的单元门，雨从雨棚边缘落下。0.6 秒 她用右手抽出信纸；1.8 秒 她把信展开到胸口高度，视线从上往下扫；3.4 秒 拇指停在信纸下端；4.2 秒 她抬眼看向画面左前方的画外。她的嘴唇始终闭合，没有台词。全镜不推近、不拉远、不摇移，脸与外套始终与 <Subject 1> 一致。

overall_soundscape:
雨点打在雨棚上的近距离连续中频，远处车流的低频，0.6 秒信纸摩擦声，3.4 秒拇指压住纸面的轻响。没有台词，也没有其他脚步声。

non_diegetic_music:
N/A
```

## Delivery check

1. Save the complete prompt in its semantic file — `canvases/<canvas>/nodes/<id>.xml` for a generation recipe, or `docs/<id>.md` when the prompt is a standalone document — mount it on the canvas as a `ref`, and add a `note` with the same text in `data.text` only when a readable canvas card is needed. The semantic file stays the source of truth.
2. Run the self-check owned by the chosen format and report it line by line with a basis: [Seedance self-check](../workflow/references/methods/formatRules/seedance.md#13-pre-handover-self-check) and [H3 self-check](../workflow/references/methods/formatRules/minimaxH3.md#11-pre-handoff-self-check). Write "unchecked" for anything not verified; never write a vague "all passed".
3. Confirm the delivered prompt still follows the rule file's block or key order, reference numbering, duration limits and fixed sentences, and that no analysis, revision notes or self-check lines leaked into the prompt body.
