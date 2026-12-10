# `project-model`

> 优先级 P0 · 负责人未分配 · 业务 crate · 路径 `crates/project-model/`

## 职责

- 定义项目清单、实体和生成 XML、语义 Markdown 与引用语法，提供增量符号、引用和诊断索引。
- 根据引用的位置和模型能力编译提示词，输出平台无关的槽位、媒体事实需求及输入指纹。
- 规划重命名和生成依赖。由 `app` 统一协调文件事务、视图、历史和运行。

## master 参考

| 路径及入口 | 保留的行为 | 替换的数据路径 |
|---|---|---|
| `packages/nodes/textNode/src/index.vue`，`generateText`、`textPath` | 编辑 Markdown、流式生成 | Markdown 文档与 text-gen；移除画布文本快照和 `assets/<node-id>/content.md` 约定。 |
| `apps/server/src/utils/media/tasks.ts`，`start`、`status`、`cancel`、`wait` | 查询、取消和恢复已付费任务 | 项目内任务记录与显式采纳。 |
| `apps/server/src/agent/mentionSources.ts`，`queryMentionNodes`、`createCanvasMention` | 搜索、预览和引用项目素材 | 项目符号与媒体引用。 |

旧项目在登记和写入前拒绝打开。旧样本用于拒绝测试和行为对照。

## 边界

`project-model` 消费纯数据。项目编辑、统一撤销、任务调度、快照和 Agent 装配归 `app`。文件授权、目录租约、修订、日志式发布、Git 操作和监视归 `workspace`。Markdown 源码定位归 `text`，媒体事实和提取归 `media`，模型目录和请求渲染归 `providers`。 `canvas` 管理视图文档和布局命令，`ui` 经 `AppHandle` 编辑与呈现。

## 允许的依赖

内部依赖为 `types` 和 `logging`。各业务 crate 通过 `app` 交换值。

| 用途 | 选择 |
|---|---|
| XML | 使用锁文件中的 `roxmltree 0.21.2`，开启位置，关闭 DTD。手写少量固定结构的规范输出，避免双解析实现。[版本](https://docs.rs/crate/roxmltree/0.21.2) |
| Markdown 词法（仅 `text`） | 复用与 rich-text 同版的 `pulldown-cmark` 偏移事件，使用 `yaml-rust2 0.13.2` 的带位置事件读取受限 YAML 1.2，禁用非必需编码功能。该库以基本维护维持稳定 API。[发布与维护](https://docs.rs/crate/yaml-rust2/0.13.2) |
| 清单及索引 | 复用工作区 Serde、TOML；快照先用持有共享记录的分桶写时复制映射，按性能验收验证。 |
| 拼音 | 固定 `pinyin 0.11.0`，MIT，无运行依赖，2026-01 发布，前版为 2023-05，发布节奏低。只开启所需的无声调读音功能。[发布记录](https://docs.rs/crate/pinyin/0.11.0) · [许可](https://docs.rs/crate/pinyin/0.11.0/source/Cargo.toml) |
| 指纹 | 使用官方 `blake3`，选择 Apache-2.0 许可。SHA-256 已在锁文件中，适合外部协议；项目内部冷读大媒体采用 BLAKE3 的 SIMD 流式哈希。引入前使用同一冷、热读样本对照吞吐和 CPU。[实现与许可](https://github.com/BLAKE3-team/BLAKE3) |
| Git（仅 `workspace`） | 使用进程内 `gix 0.91.0` 作为验证版本（2026-11 发布），MIT 或 Apache-2.0，活跃的跨平台 Rust 实现。只开启本地对象、引用和索引所需功能，禁用系统 Git 配置发现、hooks、外部过滤器与传输。Git diff 使用内部文本 blob；拒绝大或不符合工作区路径约束的对象。系统 CLI 的命令成熟，但要求额外可执行程序、Windows 安装发现、进程和环境管理；进程内路径在机器未装 Git 时也可用。锁定版本前用无 Git 的 Windows、macOS、Linux 环境验证本地事务，并检查许可证、MSRV 与安全公告。[仓库和许可](https://github.com/GitoxideLabs/gitoxide) · [功能范围](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md) · [版本](https://docs.rs/crate/gix/0.91.0) |
| 验证 | 复用 `insta`。 |

## 设计

### 项目目录和清单

```text
.git/
.gitignore
openflow.toml
entities/**/*.xml
nodes/**/*.xml
docs/**/*.md
results/<node-id>.json
canvases/**/*.json
media/imports/
media/outputs/
.openflow/cache/
.openflow/tasks/
.openflow/sessions/
.openflow/journal/
.openflow/trash/
```

新项目使用授权的空目录，建立固定目录、Git 仓库和初始提交，成功后才登记。创建过程分阶段记录，失败可重试或仅清理本次创建且身份仍一致的文件；存在陌生内容时保留并报告。已有目录需要有效清单和同一根内的仓库，拒绝旧格式、裸仓、外部 Git 目录和 Git 链接工作树。实体、文档、生成节点、画布各自允许递归子目录。场景文件由场景模块管理。

```toml
schema_version = 2
name = "客栈"

[defaults]
video_provider = "studio"
video_model = "video-preview"
```

`schema_version` 与非空 `name` 必填。`defaults` 可省略，只接受 `{text,image,video,audio}_{provider,model}` 八个键。每组同时出现或缺省，节点成对覆盖。清单无凭据和端点。拒绝未知键和版本。以下为初始 `.gitignore` 的完整内容（各扩展名模式按 ASCII 大小写均匹配）：

```gitignore
/media/
/.openflow/
*.[pP][nN][gG]
*.[jJ][pP][gG]
*.[jJ][pP][eE][gG]
*.[gG][iI][fF]
*.[wW][eE][bB][pP]
*.[bB][mM][pP]
*.[tT][iI][fF]
*.[tT][iI][fF][fF]
*.[aA][vV][iI][fF]
*.[hH][eE][iI][cC]
*.[hH][eE][iI][fF]
*.[iI][cC][oO]
*.[sS][vV][gG]
*.[eE][xX][rR]
*.[mM][pP]4
*.[mM]4[vV]
*.[mM][oO][vV]
*.[wW][eE][bB][mM]
*.[mM][kK][vV]
*.[aA][vV][iI]
*.[mM][pP][eE][gG]
*.[mM][pP][gG]
*.[wW][mM][vV]
*.[fF][lL][vV]
*.[tT][sS]
*.[mM]2[tT][sS]
*.[mM][tT][sS]
*.3[gG][pP]
*.[wW][aA][vV]
*.[mM][pP]3
*.[mM]4[aA]
*.[aA][aA][cC]
*.[fF][lL][aA][cC]
*.[oO][gG][gG]
*.[oO][gG][aA]
*.[oO][pP][uU][sS]
*.[aA][iI][fF]
*.[aA][iI][fF][fF]
*.[wW][mM][aA]
*.[aA][mM][rR]
*.[cC][aA][fF]
*.[pP][cC][mM]
```

与媒体导入/产出扩展名表做一致性测试。自动暂存仅收录受支持目录内的项目文本及 `.gitignore`、`openflow.toml`，并验证扩展名、UTF-8 和文件上限，即使外部改变忽略规则也不把二进制带进应用提交。场景数据引用的项目媒体遵循相同保留规则。

所有读写经 `workspace`。拒绝符号链接、Windows reparse point、越界路径、保留文件名和大小写冲突。语义文本为 UTF-8，可带 BOM，每文件最多 2 MiB，front matter 最多 16 KiB。增量解析失败则移除该文件的可解析贡献，保留原文与定位诊断。

### 实体 XML

```xml
<entity id="linxiao" kind="character" name="林霄" default-variant="young">
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="young" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" />
    <media id="voice" src="media/imports/young.wav" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
```

- 根的 `id`、`kind`、`name` 必填。`kind` 为 `character|location|prop|style|voice|other`。先可选纯文本 `summary`，再至少一项 `variant`。
- 变体有 `id`、`name`、恰好一个可为空的 `desc`、任意项带 `id`、`src` 的 `media`。默认变体由可选的 `default-variant` 指定，省略时取首项；首媒体为主媒体。音频角色取所选变体的第一条音频。根据文件扩展名预判类型，使用前核实。 `src` 限于 `media/imports/` 或 `media/outputs/`。
- ID 匹配 `[a-z][a-z0-9_-]{0,63}`。根 ID 跨三类目录唯一，变体 ID 在实体内唯一，媒体 ID 在变体内唯一，章节及时间标记 ID 在根内唯一。冲突双方均不可解析；移动文件不改 ID。
- 自动 ID 使用 ASCII 小写词及汉字无声调拼音，连续汉字音节拼接、词组间用连字符，空结果或数字开头用类别词补足。预留后缀位置，在项目写入队列中独占分配 `-2`、`-3` 等。显示名修改不改 ID。补全使用同一拼音函数生成全拼与首字母，多音字取确定的首读，原文和手动 ID 一并参与搜索。

### 生成 XML

```xml
<video-gen id="shot02" name="转身">
  <params duration="5" model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="shot01/look-back" />
  </inputs>
  <prompt>延续 @{script/s02}，@{linxiao/young} 缓缓转身。</prompt>
  <markers>
    <marker id="turn-end" t="3.8s" label="转身定格" />
  </markers>
</video-gen>
```

| 字段 | 约束 |
|---|---|
| 根 | `text-gen`、`image-gen`、`video-gen` 或 `audio-gen`。必填 `id`、`name`。可选 `locked` 默认 false，锁定时级联跳过且采纳须先解锁。 |
| `params` | 必填。节点 `provider`、`model` 同时提供或继承清单。音频必填 `mode`，值为 `tts`、`music` 或 `sfx`。文本允许 `vision`、`doc-glossary` 布尔值，默认 false。其他属性由指定模型与模式的目录声明类型、范围、单位、枚举、默认、必填与组合条件。缺少 schema、未知键、非法组合均阻止生成。目录规则验证后的值才传入 provider。 |
| `inputs` | 可选。有序 `ref`，各需 `role`、`target`，目标不含 `@{…}`。只保存结构化输入。 |
| `prompt` | 必填，纯文本含引用。允许暂存空文本，运行时按该模型要求诊断。 |
| `markers` | 仅音视频。各项 `marker` 需 `id`，可选 `label`。记录 `t` 或非空半开区间 `start`、`end`。视频点选帧，音频点仅导航，区间选同类型片段。 |
| 采纳结果 | `results/<node-id>.json` 单独记录最小产出指针或文本，正文按字面值使用。见「面向 LLM 编辑的格式设计」。 |

拒绝 DTD、命名空间、自定义处理指令、未知元素和属性、重复单值元素和文本中的嵌套标记。允许标准及数字字符转义、注释。XML 诊断映射到转义和换行归一前的 UTF-8 字节区间。引用须在单一文本片段内连续出现。结构化创建使用 2 空格、LF、末尾一换行、固定元素属性顺序、参数字典序和有义列表顺序。后续结构化改动只替换最小字段并规范化该片段。Agent、外部编辑保留原字节，避免行号和 Git 差异因无关格式变化失效。

### Markdown

```markdown
---
id: script
kind: script
name: 客栈
summary: 第一集
---

## 客栈初遇 {#s01}

@{linxiao} 推开木门。

## 转身 {#s02}

@{linxiao/young} 循声回头。
```

首部 `---` 分隔的 YAML 字符串映射需 `id`、`kind`、`name`，可选 `summary`。`kind` 为 `script|storyboard|lore|notes`。拒绝未知键、重复键、标签、别名、锚点和多文档。复用 `text` 的文件读取边界，在其中提供使用与 `rich-text` 一致的 CommonMark 源码区间适配；复用 `rich-text` 的原文块写回及源码模式。解析标题后缀 ` {#id}` 为显式章节锚。章节到下一个同级或更高级标题或文件尾，允许嵌套章节各自寻址。文档和分节展开保留 Markdown 正文，移除 front matter 和锚后缀。扫描正文时跳过围栏代码、缩进代码、行内代码、HTML 与链接目的地。 `text` 只返回原文件区间，语义校验由本 crate 完成。

### 引用语法

```ebnf
mention      = "@{" target "}" ;
target       = symbol | "media:" path [ "#" selector ] ;
symbol       = id [ "/" id [ "/" id ] ] [ "#" selector ] ;
selector     = "name" | "summary" | "desc" | "image" | "output"
             | "first" | "last" | "t=" time | "f=" uint | "at=" ratio ;
time         = uint "ms" | decimal "s" | uint ":" digit digit [ "." fraction ] ;
decimal      = uint [ "." fraction ] ;
fraction     = digit [ digit [ digit ] ] ;
ratio        = "0" [ "." digits ] | "1" [ "." zeros ] ;
path         = ("imports" | "outputs") "/" segment { "/" segment } ;
segment      = path_byte { path_byte } ;
path_byte    = unreserved_ascii | "%" hex hex ;
id           = lower { lower | digit | "_" | "-" } ;
uint         = digit { digit } ;
```

`digits`、`zeros` 分别为一至四位数字或零。路径段仅放 ASCII 字母、数字、`-_.~` 及百分号编码。对每段只解码一次并验证 UTF-8，拒绝解码后的分隔符、控制符、空段、点段、冒号及平台禁用名。空格、字面百分号、中文、井号和花括号按 UTF-8 字节编码为大写 `%HH`。XML `src` 与画布媒体字段使用普通相对路径，由各自文件格式转义。引用内无裸空白。纯文本中连续奇数条反斜杠转义提及，编译移除最后一条，Markdown 按解析器的转义规则保留原始区间。

| 目标 | 有效选择器 |
|---|---|
| 实体或变体 | `name`、`desc`、`image`，根另有 `summary`。 |
| 媒体成员或原始媒体 | 图像及视频支持 `image`，仅视频支持抽帧选择器。 |
| 文档或章节 | `name`，根另有 `summary`。 |
| 生成节点 | `name`、`output`，图像及视频另有 `image`，仅视频支持抽帧。 |
| 时间标记 | 裸引用取点或区间，`name` 取标签或 ID。 |

`#image` 取所选主媒体的图像或视频首个显示帧，缺失时诊断。时间归一到整数毫秒，`mm:ss` 的秒小于 60。帧号按显示顺序从零计；时间取覆盖该时刻的显示帧，时长终点排除。比例规范成万分比整数，1 等效尾帧。首尾帧取实际存在的首尾显示帧，支持 VFR；越界报告源位置。

### 按上下文编译

以下每格为「文本 / 槽位 / 回退」。`—` 表示空，字母含义见表后。先解析和验证引用形式。失败保留原文用于编辑诊断，生成被阻止；仅展示时无需为校验动态位置启动探测。

| 目标及形式 | 生图 | 生视频 | 音频（TTS／配乐／音效） | 文本生成 | 结构输入 | 文档展开中的提及 | 实体描述 | 聊天回合 | 编辑器 Chip／悬浮／画布／补全 |
|---|---|---|---|---|---|---|---|---|---|
| 人物根或变体 | D/I/i | D/I/i | N/Aᵛ/i | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 地点根或变体 | D/I/i | D/I/i | D/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 道具及其他根或变体 | D/I/i | D/I/i | N/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 风格根或变体 | S/Iˢ/i | S/Iˢ/i | S/—/— | S/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 音色根或变体 | D/—/— | D/Aᵃ/i | D/Aᵛ+P/i | D/—/— | R | N/—/— | N/—/— | C/—/— | U |
| 显式 `#name`、`#desc`、`#summary` | F | F | F | F | R | N/—/— | E¹ | C/—/— | U |
| 文档根或章节裸引用 | B/—/— | B/—/— | B/—/— | B/—/— | R | N/—/— | E | C/—/— | U |
| 文本节点裸引用或 `#output` | O/—/e | O/—/e | O/—/e | O/—/e | R | N/—/— | E | C/—/— | U |
| 图像节点裸引用 | N/I/i | N/I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| 视频节点裸引用 | N/I/i | N/Vᵣ→I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| 音频节点裸引用 | N/—/— | N/Aˡ/i | N/Aᵇ/i | N/—/— | R | N/—/— | E | C/—/— | U |
| 媒体 `#output`、媒体成员、路径、标记、`#image` 或抽帧 | X | X | X | X | R | N/—/— | E | C/V/i | U |

- **N** 为名字，显式成员带面包屑；**D** 为「N（描述）」、空描述时为 N，地点在音频提示词中由该描述提供氛围；**S** 为 D，普通槽位或纯文本时加 `style: `；**F** 为精确字段内容，缺可选摘要时为空并提示；**O** 为当前文本输出，**e** 为输出缺失错误。仅消费名字时无须有输出。
- **B** 展开正文，内部所有形式都按 N 展开，不递归展开内容或绑定媒体。这样剧本中的台词不会因引用自动插入外观提示或抢占槽位。仅 `text-gen` 可用 `doc-glossary=true` 补一次术语表，按正文首次出现的实体变体附描述，不绑定媒体。
- **I** 绑参考图。选中视频主媒体或视频输出时取首显示帧。**Iᵛ** 限支持视觉且节点 `vision=true` 的模型。显式图像引用可在支持视觉的模型上绕过该隐式附图开关。**Iˢ** 优先专用风格槽，支持不足时使用普通图像参考并保留 `style: ` 描述。**Vᵣ→I** 依次尝试原视频参考、首帧参考及纯文本。
- **Aᵛ** 尝试在当前 TTS、配乐或音效模式绑定变体的首条音频为音色参考。人物没有外观描述。**P** 与音色样本一同绑定目录中声明的引用型 voice 参数，禁止把实体 ID 当作模型音色 ID。显式 voice 冲突时优先采用显式参数并给警告。**Aᵃ**、**Aˡ**、**Aᵇ** 分别是普通音频参考、口型同步音频、背景音频，均需模型接受对应输入角色。**i** 为只保留单元格文本，缺变体媒体或可选样本给信息提示，容量、能力、来源不可用给警告。
- **X** 以中立槽位记号替换引用。成员及 `#output` 使用原始类型，抽帧返回图片，区间返回原媒体类型片段，音频点无法绑定。按消费者及类型使用目录的普通参考／附件角色，失败时给错误。**R** 无提示文本，绑定所选角色的值，角色表见下。显式槽位必绑定成功才允许运行。
- **C** 每个回合按规范地址去重，注入一张紧凑数据卡，含 ID、名称、类别与受长度限制的描述、章节摘录或输出摘要。**V** 仅对视觉模型随卡附主图或视频静帧，占同一会话附件预算。聊天显式媒体不可用时保留卡及诊断。发送时冻结上下文，卡片是数据内容。**U** 输出名称、地址及只读预览描述符，芯片保留原引用；折损状态显示地址。**E** 为实体描述中非法目标；**E¹** 只允许实体、变体 `#name`。描述内互引只读静态名称，允许互相引用，不展开描述。

| 角色 | 输入值 |
|---|---|
| `first-frame`、`last-frame`、`reference-image`、`style-reference` | 图像或视频帧。指定裸视频到首、尾帧角色时取相应帧。 |
| `inpaint-mask`、`control-depth`、`control-pose` | 图像原件。 |
| `reference-video` | 视频或视频区间。 |
| `voice-reference`、`audio-reference`、`background-audio`、`lip-sync-audio` | 音频或音频区间；裸实体取指定变体的音频样本。 |
| `system-context` | B、O 或显式 F。 |
| `attachment` | 目录声明的媒体类型。 |

纯函数 `reference_effect` 实现表格，输入解析后的目标、形式、上下文及能力，产出文字、绑定候选、参数效果和诊断。聚合器先按结构输入顺序及显式提及顺序预留强制槽，再按专用音色/口型、风格、人物、地点、其他优先级分配隐式槽，同级按出现顺序。低优先级先回退。重复裸引用与等效默认变体归一，首处展开完整文本，后续只发名称并复用关联槽。已展开的文档正文或章节再次出现时用名称。不同形式仍分别编译，槽仅在角色、媒体身份及变换一致时合并。单值角色的不同结构输入是错误。最终编号先结构角色、再提示词首次出现，能力变化以确定性规则重新编译。运行前验证模型专有组合、MIME、长度和容量，核心上限为 100,000 字符、256 槽和 4,096 次用途。字面文本与槽位片段分开，字面花括号不会成为 provider 占位符。

`providers::ReferenceSlot` 现有 `Media`、`FirstFrame`、`LastFrame`、`Text` 等在视频 `reference_order` 中复用。对新角色补充带角色的槽位和有序传输，provider 负责自身语法和附件格式。预览直接展示相同的中立计划、槽序、有效参数与诊断；支持文本渲染的 adapter 使用同一纯渲染器提供实际提示词预览。

### 媒体事实与新鲜度

1. 每修订解析一次，区分语法用途索引、按字段及成员定位的求值依赖与实际消费生成输出的执行 DAG。名称叶子、文档内部名称展开和不透明输出不再递归。以强连通分量发现自环及执行环，报告关联定位并阻止经过该分量的计划。
2. 纯编译返回 `Pending` 和去重的事实请求（类型、长度、尺寸、时长、源摘要及必要的 VFR 时间表），或 `Invalid`／`Ready`。 `app` 使用受限后台并发异步收集，仅向匹配的项目 epoch、目录版本和源修订回填。诊断可先显示静态结果。短时媒体错误允许重试，能力缺失在提交前报告。
3. 现有 `media::PlaybackBackend::extract` 排队并以 `PlaybackEvent::Extracted` 完成。补充时间表、帧和音视频区间操作。macOS 用 AVFoundation，Linux 复用现有播放后台；Windows 当前 `playback/windows.rs` 只返回不可用，先经现有 FFmpeg 工具通道提供语义提取。确切语义无法满足时报告不可用。预览和实际运行才物化，事实查询无需解码帧。任何 FFmpeg/AVFoundation 或哈希动作均在系统工作线程，期间不持有语义或项目写锁。
4. 使用带版本的域分隔和长度前缀，将有效参数、模型/adapter 语义版本、最终文本片段、槽序、选定媒体身份合成摘要。媒体身份是 BLAKE3 源字节哈希、归一选择器和变换版本。排除抽取帧哈希、临时路径、take ID、快照版本及格式空白。时间标记用解析后点/段，改标签不影响媒体值。
5. 字段、变体、章节及输出使用 Merkle 式叶子与复合指纹。默认变体和主媒体映射本身也是依赖。反向索引仅使实际读取的投影失效。只改摘要或旁系变体不传播。记录自己的摘要不一致、上游待更新两个原因。上游锁定会阻断其配方陈旧的传播，但已固定输出字节或标记被直接修改时仍失效。单节点运行允许显式使用已保存的过时上游，级联先跑必要的上游。状态区分 `MissingOutput`、`PendingFacts`、`Invalid`、`UnverifiedOutput`、`Fresh`、`Stale`，另带锁和任务状态。未核实的产出不能标作 Fresh。
6. 在 `.openflow/cache/` 按规范路径、大小、纳秒 mtime 存源摘要，额外记录可用的文件身份和变更元数据。缓存未命中才流式读；读前后复核。媒体 watcher 事件使对应条目失效，即使元组相同；监视中断或未可靠的时间精度需要复核。离线同元数据替换无法靠元组证明不变。提交前把未验证的输入暂存为内容寻址文件并同时验哈希，不匹配则重新编译或取消；可复用已验证的暂存内容。帧/片段缓存键含源摘要、选择器、物化版本和尺寸，尺寸只参与展示缓存。正常陈旧计算没有抽帧或重复读媒体。

### 参考 DSL 的语言规范

上面的 EBNF 是词法和语法的简写。以下分层为解析器和一致性测试的规范。`lower` 为 ASCII a–z，`digit` 为 ASCII 0–9，`hex` 枚举 ASCII 十六进制字符。大小写敏感，ID 1–64 字节，不做大小写修复或 Unicode 折叠。比较和显示不混用。 `media:` 是独立保留词，单独的 `media` 是合法 ID。

```ebnf
scan_open      = "@{" ;
scan_close     = "}" ;
symbol_id      = lower { lower | digit | "_" | "-" } ;
media_prefix   = "media:" ;
member_sep     = "/" ;
selector_sep   = "#" ;
fixed_selector = "name" | "summary" | "desc" | "image" | "output" | "first" | "last" ;
arg_selector   = "t=" | "f=" | "at=" ;
number         = digit { digit } ;
escape         = "%" hex hex ;

reference      = scan_open address scan_close ;
address        = media_prefix media_path address_end | symbol_id members address_end ;
members        = [ member_sep symbol_id [ member_sep symbol_id ] ] ;
address_end    = [ selector_sep selection ] ;
selection      = fixed_selector | "t=" number time_tail | "f=" number | "at=" number ratio_tail ;
time_tail      = "ms" | "s" | "." fraction "s" | ":" digit digit [ "." fraction ] ;
ratio_tail     = [ "." digits ] ;
media_path     = ("imports" | "outputs") "/" segment { "/" segment } ;
```

词法器按地址阶段识别完整 ID（或 `media:`）、分隔符、参数关键字和数字，包括字面后缀。读完根后，`/`、`#` 和结束符分别决定成员、选择器和结束；读完整数后，向前看一个标点或单位 token 即可选择时间分支。保留词最长匹配，检测其后边界；选择器后禁止尾随内容。媒体路径的斜线由其分段规则消费，遇裸 `#` 或 `}` 停止。以上 token 层是 LL(1)，每个字节线性读取，无回溯。令 `at` 的整数部分只能为单字节 `0` 或 `1`，后者分数必须全零；其他整数允许前导零，打印时去除。毫秒及万分比取精确十进制值，右补零，超规定精度是错误，无舍入。数字按 `u64` 检查溢出。比例换算到实际显示时刻时使用有界整数乘除向下取整，1 直接选择尾帧。 `1:02.5` 为 62,500 ms，`2.4s` 等价 `2400ms`。语法随清单版本，引用中无独立版本标记。

邮箱不含 `@{`，Markdown 标题属性以 `{#` 开始。扫描 Markdown 解析器给出的允许区间而不是整段源码，转义、代码及 HTML 排除有明确优先级。XML 先解码标准字符并建来源映射，再扫描文本；XML 中的 `&lt;` 只解成文字，引用语法仍由 `@{` 定界。字面 `@{` 写成 `\@{`。路径的字面 `}` 和空格分别写 `%7D` 和 `%20`，不能切断扫描。 `inputs` 和画布地址使用同一个 address 解析入口。

**解析和语义分离。** AST 只核实词法、数值形状及路径段。按根 ID（或受限路径）、唯一根类别、逐级成员、选择器与类型、输出及时间事实、最终消费者能力依次解析。实体路径最多变体和媒体两级；文档一级章节；生成节点一级时间标记；媒体路径没有符号成员。语法正确的 `script/s01#image` 是选择器类别错误。无法判定实际媒体时长时返回事实需求。

| 诊断码 | 精确跨度 |
|---|---|
| `ref.unclosed`、`ref.too_long` | 起始符至换行、同步点或 1,024 字节上限。 |
| `ref.invalid_id`、`ref.unexpected_token` | 非法 ID 或当前 token；缺失 token 用零宽点。 |
| `ref.invalid_path_escape`、`ref.invalid_path` | 非法编码或解码后的来源段。 |
| `ref.unknown_selector`、`ref.invalid_argument`、`ref.numeric_overflow` | 选择器名或参数。 |
| `ref.root_missing`、`ref.root_ambiguous`、`ref.member_missing` | 出错的根或成员，歧义附候选文件。 |
| `ref.selector_forbidden`、`ref.media_missing`、`ref.selector_out_of_bounds` | 选择器或媒体地址，附被引用文件和合法范围。 |
| `ref.context_forbidden`、`ref.slot_unavailable` | 当前用途或槽位目标，附角色和能力原因。 |

**AST 与恢复。** AST 包含借用的原始字节、全区间、带区间的根/路径段/成员/选择器、规范数值和最多一个首要语法错误。解析失败时保留已经读出的分段和期待的 token，供光标补全、逐段 hover 与错误恢复。扫描遇 `}` 完成，遇换行、下一枚未转义 `@{` 或上限时停止当前引用并从边界继续。超限的结束位置对齐 UTF-8 边界。嵌套起始符不作为成员内容。无需 rowan 或 tree-sitter，每个字段重新扫描。规范打印只打印语义值，断言 `parse(print(ast)).value == ast.value`，原文打印则保留原字节；跨度及原始拼写只对原文相等。Rename 根据 AST 仅替换根或成员 ID 的原始区间，XML 实体转义映射到原文件并重新核验期望值。上下文缺少安全映射时拒绝写入，避免扩大编辑范围。

**服务。** 使用基于不可变快照的进程内语言服务，接口支持补全、hover、诊断、定义、引用、rename 和 code actions。用 `memchr` 类搜索先定位候选起始符，O(n) 扫描，不对每个输入键运行全项目处理；变更只重扫字段或文件，受影响投影按反向依赖传播。Salsa 可以自动跟踪细查询的读集合，代价是额外缓存、生命周期和并发调试复杂度。先用显式文件和成员失效索引，预算不足而 profiling 显示重复派生时再评估。UTF-8 半开字节跨度为存储与重写单位；按预计算行起点，仅扫描命中行换算字符列或 UTF-16 code unit 列。GPUI 编辑器按它的偏移协议转换，并保持 IME 组合；外部 LSP 如实施则握手协商 UTF-8／UTF-16，缺省 UTF-16。项目可在 Zed、VS Code 打开。后续薄 `openflow-lsp` stdio 适配器需要文档 overlay、客户端版本协议、workspace/change 流、能力配置、取消和 rename workspace edit 的原子性协商。当前进程内服务不启动外部进程。扫描器提供流式结果，调用方按源文件预算处理；达到上限汇总诊断并停止分配。

**一致性。** 将有效和无效示例存统一数据文件，含规范 AST、稳定诊断和字节区间。测试加载该文件，文档和 Agent 速查由同一案例生成并检查漂移。对 Unicode、转义、前缀、截断、超长及多轮重打进行 `proptest`，另设 `cargo-fuzz` 入口覆盖不可信文本和转义往返。用 Criterion 检测纯文本 1 MiB（少量提及）p95 <0.8 ms、单个合法/非法引用 p95 <2 µs、1 MiB 密集恶意起始符线性扩展；密集输入另报输出项和内存。

| 输入案例 | 规范值或诊断 |
|---|---|
| `@{linxiao/young/voice}` | 根 `linxiao` 与两个成员 `young`、`voice`。 |
| `@{shot01#t=1:02.5}` | `TimeMs(62500)`，规范打印 `@{shot01#t=62500ms}`。 |
| `@{shot01#at=0.125}` | `RatioBasisPoints(1250)`。 |
| `@{media:imports/A%20B%7D.png}` | 路径 `media/imports/A B}.png`。 |
| `@{x#at=1.01}` | `ref.invalid_argument`，半开区间 `[7,11)`。 |
| `@{x#foo}` | `ref.unknown_selector`，区间 `[4,7)`。 |
| `@{x/young` 后接换行 | `ref.unclosed`，区间 `[0,9)`，保留根和已读取成员。 |
| `@{script/s01#image}`，存在文档章节 `s01` | 语法有效；语义 `ref.selector_forbidden`，区间 `[13,18)`。 |

### 面向 LLM 编辑的格式设计

| 候选 | 转义难点 | 编辑局部性与诊断 |
|---|---|---|
| XML | 正文的裸 `&`、`<` 需要转义，属性还需处理引号；标签必须配对。 | 显式命名的独立块便于精确替换，属性、文本及引用有字节区间。裸符号错误可给出小范围修复。 |
| Markdown + YAML | 正文可直接写；元数据冒号、井号、缩进、布尔值及列表样式容易改变结构。 | 提示词正文编辑最简单；变体及结构输入嵌套仍需精确移动或定位，多种等价拼写影响字符串替换。 |
| TOML | 多行字面字符串适合大多数提示词，三引号和数值/日期/布尔解释仍需约束。 | 列表和表头可定位，重开表、交错数组表、重复键带来跨段错误；解析器提供源跨度。 |

以 XML 作为实体和生成节点的实施基线，利用确定的标签、固定结构及精确修复；以 Markdown + YAML 作为脚本、分镜及世界观基线。签字前做格式验收：固定 24 个典型编辑（创建、漏转义、按 ID 替换描述、添加/删除一条媒体、默认切换、换模型及参数、跨文档引用、复制节点等），每格式同一语义夹具、相同上下文和工具，从干净文件开始。两种模型各跑三遍，冻结模型版本、采样配置、题目与评分脚本。分别记录首写解析失败、首写语义意图错误、一次诊断后失败、补丁范围和输出 token。用 AST 判定结果，不按格式字节判语义正确。首写语义错误优先，解析失败和修复率次之；如果 XML 未胜出或与最佳方案差距超过 2/24 个任务，将各候选失败题提交产品复核，其余模块在格式签字前可以使用抽象夹具推进。

当 XML 词法错误能确定在 `prompt` 或 `desc` 文本中，且仅把该裸符转成 `&amp;` 或 `&lt;` 后完整文档通过解析，提供可复核的精确修复。标记/正文两义时仅定位并给改写示例。Agent 文件写入保留原文，必须由下一次工具编辑或用户明确应用修复。格式化通过规范输出和局部片段，禁止隐式重写刚写入的 Agent 文件。

变体默认建议使用实体根的单值 `default-variant` 属性，省略时首项作为创建默认。切换时改一个属性，避免跨长块移动、复制或丢段；未知 ID 为错误，删除默认变体与改指针同一事务。主媒体仍按媒体顺序取首项，符合画廊排序手势且单条媒体通常只有一行。Agent 可查询合法成员和当前默认。每文件仅一个对象，提示允许多行，参数可按单属性行布局，媒体记录保持扁平。画布 JSON 缩进两空格、固定对象键顺序、保留节点/边列表顺序，无大型内联正文、二进制或生成配置。

**产出所有权。** 生成 XML 只存配方。原 `output` 由受应用管理、Git 跟踪的 `results/<node-id>.json` 替代，顶层保存 `version`、`node` 与 `src` 或 `text` 之一。 `src` 为不可变产出文件路径，`text` 是 UTF-8 字符串。 `node` 必须等于文件名且存在同 ID 生成节点。文件工具将结果目录识别为应用管理区，编辑输出经采纳或版本恢复；外部手写需通过同一所有权验证。摘要、take ID、候选、checkpoint 和 recipe 历史仅写 `.openflow/tasks/`，以输出内容、节点与任务记录关联。恢复无记录的输出为 `UnverifiedOutput`，允许作为可用的既有输出读取，运行面板显示状态待验证，级联将未锁定者列入计划。禁止一份媒体路径被两个产出清单宣称所有，合法复用经符号引用，应诊断 `project_model.output_owner_conflict` 并列出双方。直接复制配方不会复制输出。重命名节点同时搬迁并修改产出清单和活动任务的归属关联，不改物理 take 路径。Git 恢复可恢复最小采纳状态；历史机器信息缺失不伪造摘要。

```json
{
  "version": 2,
  "node": "shot02",
  "src": "media/outputs/take_02.mp4"
}
```

文件工具在写入后用拟发布内容与最新快照同步完成语法、重复 ID、未知参数和断链诊断。返回已写修订和 `file:line:column [code] message`、可用时提供 具体的 替换建议，最先返回本次触及的错误，最多 20 条有序记录，附省略数及下一页查询入口。动态事实可回 `pending`，稍后查询。冲突返回当前修订、当前内容（超工具限额时提供授权分片读取范围）及已冲突字段，避免 Agent 旧读盲重试。直接改根 ID 造成断链时，仅在同一路径、已知前后修订能唯一证明改名的前提下提供「修复上次重命名的引用」，否则提供 Relink 候选。变更定义及所有使用统一走 rename 工具。

`semantic_query` 用短字段返回合法符号、成员、可用选择器及候选新 ID（建议不预占），可按搜索和页筛选，默认 20 条。创建/改名时仍由事务验证唯一性。 `semantic_rename` 是唯一语义多文件改名工具。Agent 精简速查注入限 320 tokens，当前回合卡片最多 20 张且总文本限 2,000 tokens，视觉附件遵循模型和既有聊天预算。项目摘要按类别计数和用户明确选取的符号，整文件只经显式读取。以下为速查内容形状，固定错误示例取一致性夹具：

| 文件／常见任务 | 最小例子 |
|---|---|
| 清单 | `schema_version = 2` 与 `name = "Project"` 各一行。 |
| 实体 | `<entity id="hero" kind="character" name="Hero"><variant id="base" name="Base"><desc /></variant></entity>` |
| 节点 | `<text-gen id="draft" name="Draft"><params provider="p" model="m" /><prompt>@{hero#desc}</prompt></text-gen>` |
| Markdown | `---\nid: script\nkind: script\nname: Script\n---\n## Opening {#s1}\n@{hero}` |
| 画布 | `{"openflowCanvas":true,"version":2,"viewport":{"x":0,"y":0,"zoom":1},"nodes":[],"edges":[]}` |
| 结果 | 应用管理 `{"version":2,"node":"draft","text":"Opening"}`。 |
| 引用 | `@{hero/base}`、`@{script/s1}`、`@{shot02/turn-end}`、`@{shot02#t=2.4s}`、`@{media:imports/A%20B.png}`。成员用 `/`，内置选择器用 `#`。先查询，改 ID 使用 rename，XML 正文转义裸 `&` 与 `<`。 |

### 画布数据与投影

```json
{
  "openflowCanvas": true,
  "version": 2,
  "viewport": {
    "x": 0,
    "y": 0,
    "zoom": 1
  },
  "nodes": [
    {
      "id": "c01",
      "type": "ref",
      "position": {
        "x": 10,
        "y": 20
      },
      "data": {
        "target": "linxiao",
        "view": {
          "activeVariant": "young",
          "collapsed": false
        }
      }
    }
  ],
  "edges": []
}
```

根标识和版本必填，节点 ID 与边 ID 画布内唯一，坐标有限，缩放使用画布的有效范围。节点可选 `size`、`parentNode`；子节点坐标相对组。持久边只有 `id`、`source`、`target` 和可选 `label`，为视觉注释，无数据端口。固定节点类型为：

| 类型 | 数据 |
|---|---|
| `ref` | `target` 是任意有效符号地址。可选 `view.activeVariant` 作用于实体根卡片，`view.collapsed` 默认 false。解析仅通过 ID，破损卡显示地址。 |
| `note` | `text` 为板上注释 Markdown，其文字不进入语义图。 |
| `group` | 可选名称、组样式。原 `canvasGroup` 的布局和编组行为迁入。 |
| `media` | 项目相对 `src`、可选标签。能作为 `media:` 引用源。 |
| `scene`、`trumanmap` | 受各模块验证的项目内 `src`、可选标签。场景数据由模块持有。 |

以依赖源根、消费根、用途类别（结构输入或提示词）做聚合。每组最多一条投影，优先精确挂载目标，再按画布节点 ID 顺序选端点；目的节点须为根生成卡；原始媒体按路径匹配。视口裁剪前完成映射，避免平移时跳边。重复挂载仍可从任一卡检查完整用途。拖线选定合法角色后通过事务写 `inputs`，更换占用的单值槽需明确选择替换；删除结构投影边移除对应 XML 用途，提示词投影边定位到源码。画布 Delete 只解除挂载。重命名按最新索引扫描所有画布，改目标及受影响的变体局部值。存在无法排除的损坏源时阻止改名。

同项目粘贴新建视图实例。跨项目粘贴预览经授权来源的完整依赖闭包（包括名字依赖和媒体），按内容复用安全的媒体、按新 ID 重映射，成功后一次发布闭包和挂载，支持取消。受损或未授权来源不可导入。场景、媒体及 frame analysis 的播放、分析和导出能力继续由各工具提供，分析产物可加入媒体或语义文本。插件中的 provider 继续经模型目录运行，画布类型封闭。

### 项目事务、WAL 与会话撤销

`ProjectTransaction` 是一个手势或显式命令，含受影响的逻辑字段、预期值、来源修订和补丁。单项目写队列按已授权 epoch 排序。XML 用根/成员与字段定位，Markdown 用锚和有明确前置文本的区间，画布用节点/边 ID 和属性。排序记录受影响成员的位置锚。创建/删除用缺失或完整身份/内容前提。每个补丁在最新修订上验证，互不相交的更改安全重放，重叠、缺锚或无法证明的位置冲突。生成采用、改名和角色绑定在重放后重新校验。项目范围找全文件的操作还校验目录清单及 watcher 代数，外部突变时重算或报告。

创建时分配 ID、立即排队写文件，含挂载则为同一事务。UI 先更新内存，新卡显示保存中。文本键入空闲约 300 ms 或失焦后合并落盘；Run、重命名、手动保存、切换项目和撤销前冲刷。拖拽释放才写。视口每次手势合并为视图补丁。失败保留缓冲区，避免覆写磁盘版本。通常的单小文件经后台暂存、同步、原子替换，UI 可在下帧继续输入。验收独立测量反馈和持久化，并模拟磁盘卡顿。

| WAL 阶段 | 动作 |
|---|---|
| 准备 | 同卷暂存和必要的 before/after 内容或移动引用，记录事务 ID、路径、文件身份、修订、指纹，持久化 intent 和目录。逐文件检查后才进入决策。可取消至决策前。 |
| 发布 | 同步写入 commit 标记，按固定顺序逐个核验与替换，再同步受影响目录。一次性发布内存快照与事件。监视器延后读取在途事务路径。 |
| 恢复 | 打开取得租约后先重放。无决策的记录丢弃本次暂存；有决策的按 before／after 状态幂等续做。发现第三方内容时保留其文件及恢复证据，给恢复界面并暂停依赖写入。持久发布完成后才能清理日志。 |
| 外部交互 | 租约串行化 Openflow 写入；Git、编辑器或 shell 可看见磁盘中间态。用平台最强的检查替换、前后修订校验及恢复保留冲突内容；独立外部进程没有跨文件原子可见性保证。 |

统一撤销和重做存本次打开会话、整个项目的用户事务，每次按最新内容应用逆／正向补丁并走 WAL。创建、移除、改默认、重绑、文本字段、画布操作及采纳进入相同顺序。新用户操作截断 redo；外部和 Agent 编辑不进入或清空用户栈。冲突全项停止，保留两栈，可查看差异、显式放弃冲突项或提交人工合并。付费任务不随撤销撤回，输出与回收站恢复可纳入逆补丁。最多保留 256 项或 64 MiB 逆补丁，以先达到者为界，超大单项独立暂存。关闭清空会话历史；Git 提供跨会话版本。Agent 与未提交用户缓冲冲突时，展示磁盘、缓冲区及差异，支持保留任一或手工合并，选择后复核修订。

### Git 提交、历史与恢复

初始提交包含清单、忽略规则和 `canvases/main.json` 的空画布。创建等效于在根执行 `git init` 并提交，默认分支 `main`。首次自动提交用应用内明确标识 `Openflow <openflow@localhost>`，用户手动提交用应用配置的身份，缺省同样使用该本地身份；均不要求系统 Git。内置默认由用户触发「创建检查点」，初始提交自动，闲置、Agent 开始、级联开始和关闭均不静默提交。默认标题按 `Initialize project`、`Checkpoint: <title>`、`Restore: <short-commit>` 模板，普通检查点允许用户编辑标题。无差异不生成提交。提交前冲刷事务，基于稳定文件修订生成树；检测外部暂存、未完成合并或 HEAD 改变，提示先在外部完成操作。保留外部 index，使用锁与预期引用值发布索引/HEAD，断电跨步骤恢复时按 journal 中记录的索引及 HEAD 前后版本校验，遇陌生状态要求处理。应用仅读取授权本地 Git 对象，拒绝链接、子模块工作树写入和不安全路径。不运行仓库 hooks 或外部过滤命令。

版本历史按当前 HEAD 的可达提交分页显示标题、时间、作者和短 ID，选中显示文本文件变化（新增、删除、修改）；只读预览可加载相关媒体的存在或回收状态。恢复文件或受管理项目是一个经预览确认的 `ProjectTransaction`，从选定 tree 安全读取 blobs，依据当前修订补丁工作树与媒体，并由用户决定是否创建新检查点。保留 HEAD、分支和无关文件。全项目恢复对受管理且将在目标版本中消失的文本显示删除列表，保存冲突和未提交改动可先做检查点。恢复自身可撤销，无 reset。应用写入仅面向当前工作树，不替用户 pull、merge 或 checkout。

识别外部 checkout/pull 的 Git 锁和 HEAD/索引变化，在稳定后批量重扫受管理文件；不等待 Git 锁解除时显示更新中并继续接收编辑缓冲，发布前检查修订。后台 watcher 漏报时焦点回归、提交、恢复或清理前核对 Git ref 和监视代数。发生合并冲突时保持源码并识别 Git 未合并索引状态，标出 XML/Markdown/JSON 的冲突标记区间，相关源不进入可运行图。修复后的原文通过重新索引恢复。项目事务的自写回声只有路径、身份和修订吻合才抑制，Git 引用变化独立处理。

### 媒体回收站

托管路径分配不可变，替换图片或采纳新 take 产生新路径。媒体目录和产出不进入 Git。保守引用根包括所有当前符号、所有画布、场景中的受托管媒体、当前 Git HEAD 文本树、运行中暂存输入、WAL 中未完成文件移动。按项目相对路径精确计数，内容哈希用于验证，不能把不同路径的引用混算。HEAD 未跟进工作树的移除时，媒体继续原位，由后续提交/checkout 稳定后重新判定。冲突、损坏文件或不可读 HEAD 导致无法证明零引用时推迟。

变体移除/换图、节点或实体删除、旧 take 被替代、候选未获采纳会触发检查。对作废或仍待选择的未采纳候选，在任务终态且无使用者后移入回收站，候选 UI 仍可从受授权的回收路径浏览；采纳同一事务恢复媒体原位并更新结果清单。使用同一 WAL 事务核对路径、内容哈希、修订和引用代数，再移动到 `.openflow/trash/files/<trash-id>/<basename>` 并发布 `.openflow/trash/entries/<trash-id>.json`，字段包括 `version`、`original_path`、`blake3`、`size`、`reason`、`removed_at`（UTC）和适用的 `symbol`、候选标识。已存在的历史撤销项引用回收标识而非阻止移动。撤销从回收站恢复原文件，新冲突由整事务预检发现。应用恢复 Git 版本时查原路径和哈希，尚存则一并恢复。原位路径已被外部换成不同内容或回收站同路径有歧义时提供诊断与选择。管理的唯一文件名避免正常路径重用。不可恢复时保留引用，显示媒体缺失并允许重新链接。外部 checkout 恢复的引用也能通过同一命令恢复媒体，优先自动调和唯一匹配且工作树稳定的恢复项。

以入站满七天为到期，打开、关闭项目检查，不使用空闲定时器。永久清除前重新核对 HEAD、工作树、活动任务与 WAL；已被重新引用的条目先恢复或保留。手动「立即清空」展示条目数、字节数，以及即将失效的撤销项/候选，明确确认后清理可删项。 清除成功后相关撤销记录保留诊断或可显式移除；不产生无法静默兑现的撤销操作。回收页面显示用量、原因和剩余天数，按需计算。任务历史仅在媒体可用期限内展示可操作预览，过期时保留任务结论。

### 调度、快照与 Agent

`app` 按选定目标的依赖图生成确定性层序，跳过可复用产出和可用锁定产出，复用 `AppHandle::quote_generation` 的报价路径。列出节点数、跳过项、可用报价与未知费用，确认绑定计划修订、授权范围和额度。Auto Cascade 对已确认范围按层采用；Step with Gate 每层完成后等待用户选择候选和调节标记，再重算下层。计划扩大或价格越界则重新确认。失败仅阻断依赖分支，保留成功候选。取消停止未提交任务，尝试取消进行中的任务。迟到的结果只保存候选，采纳核对当前配方、锁和输出基线（明确选用旧结果可显示过时）。

`.openflow/tasks/<task-id>.json` 持久 pending、running、提交未知、ready、failed、cancelled、adopted 状态和固定的 provider、模型、编译文段、参数、源摘要、输入摘要、checkpoint 与候选清单。为未终结任务保留已验证暂存。恢复按项目工作区权限走现有 checkpoint 和幂等投递；无远端确认时避免再付费。缓存过期与淘汰按字节预算，避免淘汰当前任务暂存。

`app` 消费文件批次、目录和媒体事实，在后台更新按成员结构共享的 `Arc<SemanticSnapshot>`。事件推送项目 epoch、单调版本、快照和变更路径/符号。失帧、切换项目或重开面板通过 `semantic_snapshot()` 获取当前值；旧任务结果舍弃。UI 同步读取预计算中文名、规范路径、全拼与首字母，按前缀、词匹配、有限子序列排名，最多 50 条。hover、诊断和下划线使用同一快照并核对源码修订。预览以路径、版本和尺寸为键请求缩略图/帧，先显示占位。新输入先扫描编辑块，后台编译更新实际结果。渲染不启动 I/O 或编译。文件索引监视覆盖关闭文件；忽略 cache、tasks、sessions、journal、trash 的业务源变更。

Agent 使用当前跨平台 workspace 文件工具接入修订校验、事务和校验反馈，不把钩子放在 macOS 专属执行 host。合法权限内的 shell 文件修改通过 watcher 接收。只增加 query 和 rename 语义工具。Agent 消息以符号引用请求数据卡，回合内冻结资料及授权媒体。模型回复的提及先诊断再由用户明确应用到节点。项目会话由 `.agent/sessions/` 改为 `.openflow/sessions/`，项目指令和技能继续独立。

## 用户体验与交互流程

按 [布局](../../design/LAYOUT.md)、[交互模式](../../design/PATTERNS.md)、[页面规格](../../design/SCREENS.md) 和 [控件指南](../../design/UX_GUIDELINES.md) 使用共享控件、主题、现有拖拽阈值、焦点和本地化。流程只在执行需确认的操作时使用覆盖层，编辑持续在停靠区完成。

| 流程 | 进入、动作与结果 |
|---|---|
| 打开库 | 工作区左栏新增「库」，含实体、文档、生成节点分类。库可拉宽到 420，默认 280，最小 220，按标签独立记忆。支持类别筛选、中文、拼音与首字母，虚拟化缩略图网格。空库给「新建实体」和导入；无结果显示清筛选；刷新时保留当前选择，图片加载占位。 |
| 库内快速创建 | 点「新建」或从命令面板打开顶部行。名字、类别、图片投放区即全部必需交互，Enter 保存，Escape 收起且保持搜索。新卡立即可见，写入中向辅助技术提示状态。创建成功选中卡并切到 Inspector，聚焦名称。在库上放若干系统图片按文件名与所选类别预填，确认批量创建。每个图生成一实体，显示正在导入、撞名 ID 与失败原因，能重试。键盘可用文件选择器。 |
| 画布旁 Inspector | 右栏与 AI 助手用页签切换，宽度 320–640，默认 380。创建、双击或在 Inspector 页签下选中 ref 更新同一编辑实体；多选显示数字和可批操作。名字和类别，变体标签、默认命令、描述、媒体网格与「被 N 处引用」按序排列。默认变体动作写根字段，画廊重排首项改主图；键盘菜单提供上移、下移、设为主图。失焦写入，保存状态与冲突可从面板回看。离开选中项前提交或保留缓冲。AI 运行继续但不抢焦点。 |
| 窄窗口 | 960×700 固定保留中心至少 420，Inspector 显示时左栏降到 220、右栏 320，剩余分隔线预算不足时先折叠左栏（可用快捷键或库命令切回）；Inspector 关闭时保留左栏，右栏按既有阈值折起。分屏时合计至少 640，两侧无法满足时保持最后主动的中心页面，保留恢复位置。手动折叠不自动重开。 |
| 挂载和拖放 | 库卡或 Inspector 标题可拖到画布空白，新建 ref，位置由世界坐标确定。多选按库中顺序在投放点形成行，同一次可撤销。键盘选卡后菜单「添加到画布」在视口中心执行；可剪贴板复制。拖到编辑区在插入点写提及，键盘 `@` 插入等价。拖到生成卡以单次修改追加提及（显示计划）；拖到输入把手才进结构角色选择器。目标高亮明确显示接受方式，Escape 或拒绝投放无写入。 |
| 画布优先创建 | B2、双击空白或键盘打开加节点菜单，选「新建实体」及类别，立即创建 XML 和 ref 并在 Inspector 聚焦名字。卸载后不会留半个事务。系统图片投到画布打开就地小菜单，选择「媒体节点」或「从图像新建实体」；同一操作包含导入、语义文件及挂载，可整项撤销。 |
| 编辑生成节点 | 卡片显示名称、类别、当前采纳结果、状态和运行操作。未生成显示占位和可运行状态。Inspector 使用同一模型目录生成参数表单，选择模型后显示不再兼容的字段和可修复项。提示词有 Chip、来源跳转、内联诊断、编译预览；预览显示实际文本、已绑定槽与未绑定原因。改配方后老结果继续可预览，相关状态反映过时。点击状态查看自己/上游原因；锁只作用于采纳和级联，解锁后重新评估，无静默运行。 |
| 挑片与级联 | 卡上有在跑、等待验证、待选择或失败状态和可用重试动作。打开候选带显示选中预览、日期、费用、回收剩余天数和「采纳」。采纳更新所有挂载并进入撤销。级联面板先列受影响节点、缓存/锁定项和费用，选自动或逐层审批；后者停在可继续、取消、选择候选及调节标记的状态。显示跳过和阻断原因，可从相应节点回看。 |
| Rename 和 Relink | Inspector 的 ID 菜单打开改名输入、校验以及文本/画布改动预览，提交后刷新所有挂载并保持所选对象。错误或版本冲突给受影响文件，可重算。缺失卡显示 ID，媒体缺失显示路径和「从回收站恢复」或替换。Relink 打开按可用类型过滤的候选列表，局部挂载替换与改语义引用区分入口。删除语义源显示引用计数并按可撤销删除控件处理；画布删除只解除挂载。 |
| 文档和聊天 | 从库打开文档中心标签，源码和富文本共享语义 Chip；按上下键预览，`/` 钻取、`#` 选内置，Enter 插入，Escape 退回原焦点。失效引用可查看合法替代，代码内保持文字。Inspector 的「发送到助手」将目标加入现有草稿并切右栏，聊天回复可预览合法引用，应用到节点由用户确认。库、画布和编辑器用相同寻址，不自动跳转打断输入。 |
| 历史和清理 | 标题栏「版本历史」与「对话历史」有独立入口。停靠历史列表打开只读差异和恢复范围，显示本地改动或媒体缺失，提交前可复核。版本恢复后可撤销且可创建新检查点。回收站状态显示占用、原因及剩余天数，支持单项恢复及确认清空。 |

## 接口契约

以下为新增公开边界，已有接口的适配见实施计划。核心只持有不可变值。私有字段的类型用构造函数建立。字段级的来源范围均关联路径和版本。

```rust
pub struct SymbolId { }
pub struct Target { }
pub struct SourceFile { }
pub struct MarkdownSourceView { }
pub struct FileDelta { }
pub struct SemanticSnapshot { }
pub struct ReferenceEffect { }
pub struct CompilePlan { }
pub struct ModelSchema { }
pub struct MediaFacts { }
pub struct MediaFactRequest { }
pub struct Diagnostic { }
pub struct RenamePlan { }
pub struct RunLayers { }

pub enum Consumer {
    ImagePrompt,
    VideoPrompt,
    AudioPrompt(AudioMode),
    TextPrompt(TextPromptPolicy),
    Input(InputRole),
    ExpandedDocument,
    EntityDescription,
    Chat,
    Display,
}

pub enum CompileResult {
    Pending(Vec<MediaFactRequest>),
    Invalid(Vec<Diagnostic>),
    Ready(CompilePlan),
}

pub fn parse_id(value: &str) -> Result<SymbolId, Diagnostic>;
pub fn parse_target(value: &str) -> Result<Target, Diagnostic>;
pub fn scan_references<'a>(source: &'a str, ranges: &'a [Range<usize>]) -> impl Iterator<Item = SpannedReference<'a>> + 'a;
pub fn parse_source(file: SourceFile, markdown: Option<MarkdownSourceView>) -> FileDelta;
pub fn update_snapshot(previous: Option<&SemanticSnapshot>, update: SemanticUpdate) -> SemanticSnapshot;
pub fn hover(snapshot: &SemanticSnapshot, target: &Target) -> Result<HoverData, Diagnostic>;
pub fn definition(snapshot: &SemanticSnapshot, target: &Target) -> Result<SourceLocation, Diagnostic>;
pub fn code_actions(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair>;
pub fn complete(snapshot: &SemanticSnapshot, query: CompletionQuery<'_>) -> Vec<CompletionItem>;
pub fn resolve(snapshot: &SemanticSnapshot, target: &Target) -> Result<ResolvedTarget, Diagnostic>;
pub fn reference_effect(target: &ResolvedTarget, form: &Target, consumer: Consumer, model: &ModelSchema) -> ReferenceEffect;
pub fn compile(snapshot: &SemanticSnapshot, node: &SymbolId, schema: &ModelSchema, facts: &MediaFacts) -> CompileResult;
pub fn plan_rename(snapshot: &SemanticSnapshot, from: &Target, to: &SymbolId) -> Result<RenamePlan, Diagnostic>;
pub fn plan_run(snapshot: &SemanticSnapshot, targets: &[SymbolId]) -> Result<RunLayers, Diagnostic>;
```

| 公共值 | 读写契约 |
|---|---|
| `SourceFile`、`FileDelta` | `SourceFile::new(path: String, revision: String, bytes: Arc<[u8]>) -> Self`，`FileDelta::remove(path: String) -> Self`。增量包含有效源、无效源诊断或删除。 `MarkdownSourceView` 持有同一修订的 front matter 字段、标题、锚与正文允许跨度。 |
| `SpannedReference`、`Target` | 暴露原文、分段范围、规范地址或首要错误与预期 token。 `Target::as_str(&self) -> &str` 为规范地址。 |
| `SemanticUpdate` | 一个一致批次的文件增删、目录修订与媒体事实结果。结果带原请求版本，过时值被调用方舍弃。 |
| `SemanticSnapshot` | `version(&self) -> u64`、`diagnostics(&self, path: &str) -> &[Diagnostic]`、`references(&self, target: &Target) -> &[Usage]`、`freshness(&self, node: &SymbolId) -> Option<Freshness>`、`symbols(&self) -> impl Iterator<Item = &SymbolRow>`。使用项包含来源、范围、角色和目标。 |
| `CompletionQuery`、`CompletionItem` | `CompletionQuery::new(source: &str, cursor_byte: usize, limit: usize) -> Self`。结果含插入范围、规范地址、标签、类型、命中区段和预览描述符。非法光标偏移返回空列表。 |
| `ResolvedTarget`、`RenamePlan`、`RunLayers` | 目标提供显示信息、定义和投影。改名计划导出带期望修订的最小源码改动，由 app 补充画布/产出；运行计划提供有序 ID、重复使用及跳过原因。 |
| `ModelSchema` | 输入为模型选择、模式、目录版本、参数规则、约束、角色及限制。生成和预览使用同一个 adapter 版本。 |
| `MediaFacts`、`MediaFactRequest` | 请求由路径、修订和事实类别组成；结果载有 MIME、大小、源摘要、尺寸、时长、帧时间表各子集或类型化错误。 |
| `ReferenceEffect` | 输出 `PromptPart` 文本/槽位片段、槽候选及其优先替代、参数效果和诊断。候选带角色、源身份、变换和是否必须。 |
| `CompilePlan` | `node(&self) -> &SymbolId`、`fingerprint(&self) -> &str`、`prompt(&self) -> &[PromptPart]`、`slots(&self) -> &[BoundSlot]`、`params(&self) -> &TypedParams`、`diagnostics(&self) -> &[Diagnostic]`。槽含编号、角色、源谱系、变换和期望摘要。 |
| `Diagnostic` | 代码、严重度、UTF-8 半开跨度、文件修订、关联项及可选定点修复。工具层转换为一基行列。 |

```rust
impl AppHandle {
    pub fn semantic_snapshot(&self) -> Result<Arc<SemanticSnapshot>, AppError>;
    pub async fn commit_project_edit(&self, edit: ProjectTransaction, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub async fn undo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn redo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn rename_symbol(&self, from: Target, to: SymbolId, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub fn preview_compilation(&self, node: SymbolId) -> Result<TaskHandle<CompileResult>, AppError>;
    pub fn plan_semantic_run(&self, targets: Vec<SymbolId>) -> Result<TaskHandle<RunQuote>, AppError>;
    pub fn run_semantic_plan(&self, quote: RunQuote, mode: CascadeMode) -> Result<TaskHandle<RunSummary>, AppError>;
    pub fn checkpoint_project(&self, title: String) -> Result<TaskHandle<CommitSummary>, AppError>;
    pub fn project_history(&self, query: HistoryQuery) -> Result<TaskHandle<HistoryPage>, AppError>;
    pub fn preview_project_restore(&self, target: RestoreTarget) -> Result<TaskHandle<RestorePlan>, AppError>;
    pub async fn restore_project(&self, plan: RestorePlan, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub fn project_trash(&self, query: TrashQuery) -> Result<TaskHandle<TrashPage>, AppError>;
    pub async fn restore_trashed_media(&self, entry: TrashId) -> Result<TransactionReceipt, AppError>;
    pub fn purge_project_trash(&self, approval: TrashPurgeApproval) -> Result<TaskHandle<TrashReport>, AppError>;
}
```

`app` 只向 UI 重导出惯用的无路径授权值。`ProjectTransaction::new(project, patches)` 接收 epoch 与有序补丁，形状为带预期身份的创建/删除、带预期值的 XML 字段/成员、带预期文本/修订的 Markdown 范围、带预期受影响值的画布命令。回执含事务 ID、版本、影响路径及撤销/重做状态。报价带运行范围、上下游版本和价格边界。版本历史以 HEAD 固定游标分页，恢复计划带目标 commit、期望版本、增删文本与媒体处置。回收列表带占用、状态及过期 UTC 时间，清空授权包含项目、条目及确认时摘要。预览、报价、阶段执行、恢复扫描和历史查询为可取消任务；WAL 持久决定后完成发布或留可恢复状态。逐层审批用既有 app 审批接口携带候选列表。

### 所需端口

| 提供方 | 所需能力与测试替身 |
|---|---|
| workspace | `read/list/watch`、安全修订批次 `publish_batch(batch, cancel)` 和 `recover_project()`、本地 `init_repository()`、`checkpoint_tree(expected_head, entries)`、历史分页和读取 blob。使用临时授权根、注入断电与身份替换。 |
| text | `scan_markdown(source)` 返回头部字段、标题及引用可扫描范围，测试提供固定跨度。 |
| media | `probe_facts(source, requirements, cancel)` 与既有可取消 `extract` 的新请求；模拟器独立记录探测、解码及物化次数。 |
| providers | `model_schema(selection)`、`render_generation(parts, slots, parameters)`；脚本 Provider 核对消息、附件、槽序及实际请求。 |
| agent | 普通文件工具传预期修订并接收降量诊断，语义工具 query/rename；测试捕获同一 writer 的操作和冻结卡片。 |

编辑器库经宿主提供通用内联装饰范围和动作，语义 Chip 保留原文；项目编辑会话拦截提交后 Undo/Redo 交给 app，库仍处理 IME 临时组合。

核心编译和诊断接受上述端口的结果值，避免回调或等待。这些结构跨任务需要 `Send + Sync`。磁盘、git、解析、编码和网络任务在后台；UI 只作有限同步查询。进度沿用 `types` 任务事件，包含扫描、事实采集、暂存、提交、恢复、采纳及最终结果。

### 事件与错误

`app` 对外发布 `SemanticSnapshotChanged { project, version, snapshot, paths, symbols }`、`ProjectHistoryChanged { project, version, can_undo, can_redo }`、`ProjectEditConflict { project, transaction, paths }`、`RepositoryChanged { project, head, status }` 与 `ProjectTrashChanged { project, version }`。订阅延迟时从快照恢复。

| `project_model.` 下稳定代码 | 条件 |
|---|---|
| `unsupported_project`、`invalid_manifest`、`invalid_xml`、`invalid_markdown`、`invalid_schema` | 格式或结构错误。引用专项代码见 DSL。 |
| `duplicate_id`、`dependency_cycle`、`missing_output`、`output_owner_conflict`、`output_unverified` | 根或成员歧义、生成环、无可用产出或产出归属损坏、无运行证明。 |
| `model_unavailable`、`invalid_parameter`、`required_slot_unavailable`、`limit_exceeded` | 预检失败。 |
| `implicit_slot_dropped`、`no_variant_media` | 分别为回退警告和媒体缺失信息。 |
| `revision_conflict`、`recovery_required`、`stale_plan`、`cancelled` | 写入、恢复、任务计划或取消问题。 |
| `git_conflict`、`git_unavailable`、`media_purged` | 合并或暂存冲突、仓库不可用、媒体已过期。 |

UI 把代码、状态和操作映射到 en、zh-CN 词条。日志只收集等级、计数、时长、阶段与稳定错误码，不记录路径、作品名称、提示词、凭据或原始远端错误。格式不兼容改动需升级清单版本。

## 对其他模块的要求

- [app](app.md)、[workspace](workspace.md)、[canvas](canvas.md) 共享写入和撤销路径，Git 历史与文件补丁明确协调。
- [text](text.md) 与 [ui](ui.md) 保持原文和跨度。UI 不绕过 app 读取文件。
- [providers](providers.md) 提供目录规则及槽位适配，[media](media.md) 提供可取消事实和物化。
- [agent](agent.md) 的文件工具返回修订及语义诊断；工具、显示和富文本编辑不互相隐式格式化。

## 验收与测试

- 对 XML、Markdown、清单、结果、画布做规范样本和非法样本快照，覆盖 Unicode 转义区间、代码排除、路径与 ID 歧义、成员改名及移动。旧格式打开零写入。
- 表格每一行每种消费者做 `insta`，覆盖视图/视觉开关、术语表、重复、音频模式、容量与降级，假 provider 比对预览与请求。错误预算时零提交。
- 跨系统测 VFR、尾帧及片段；陈旧检查零解码，编辑旁系变体/摘要/标记标签/布局不使无关节点变旧。同 stat 的 watcher 替换使摘要失效。
- 注入 WAL 每步崩溃、外部重叠/不交叠、关闭画布改名、跨面板撤销、Git 锁与冲突标记、恢复版本。断电恢复无半批事件。测试无系统 Git、HEAD 引用保护、到期和手动清空，保留所有仍引用媒体。
- 模拟未知付费响应、重启恢复、迟到任务、分支失败与取消，确认不重复提交。验证候选采纳/撤销、引用计数与回收剩余天数。
- UI 集成覆盖键盘和 IME、立即创建、拖入提示词、多选、窄窗焦点、Inspector/聊天切换、回收/Git 历史、版本事件落后。生成 en/zh-CN、明暗两主题、1280 与 960×700 的相关快照。

以 Apple Silicon SSD 的 release 构建测 p95，分别报告三系统的数据与差异。夹具含 5,000 文件／20 MiB 文本、5,000 符号与 30,000 成员压力组。

| 预算 | 验证 |
|---|---|
| 5k 补全 <2 ms，30k ≤5 ms | 回放 1,000 次中文、路径、拼音前缀和首字母查询，最多 50 条，测光标解析和排名，无 I/O。 |
| 5k 首快照冷 ≤1.5 s，热 ≤600 ms，常驻增量 ≤96 MiB | 冷/热记录、含 Markdown 与 XML，无媒体哈希/解码。清单和恢复之后 100 ms 内呈现可交互外壳。 |
| 单文件增量 ≤20 ms；5k 反向扇出 ≤250 ms | 文件 <16 KiB 且影响 ≤50 时，以及全扇出压力。记录克隆条数、共享未改记录和 UI 帧影响。 |
| 本地回显在 16.7 ms 内，小文件持久提交 ≤50 ms | 小于 16 KiB，含 journal 和目录同步，键入停 300 ms 后计落盘。注入 250 ms 磁盘阻塞，输入延迟仍满足下帧。 |
| 重复陈旧查询零媒体读 | 按文件追踪读字节、事实探测与帧解码。在 16 KiB、1 GiB 同语料比较 SHA-256/BLAKE3 冷读，独立测已验证暂存复用。 |
| DSL 单引用 <2 µs，1 MiB 稀疏扫描 <0.8 ms | Criterion，验证语义与错误样本；记录加倍密集输入时的耗时和内存，检查线性。 |

## 待定问题

| 产品决定 | 建议 | 依赖 |
|---|---|---|
| 实体/节点 XML 是否通过 LLM 编辑评测 | 先按 XML 规格准备同语义夹具，签字前按评测排序复核 XML、Markdown+YAML 与 TOML。 | 阻塞持久语法签字，核心与视图接口可先验证。 |
| 是否增加自动检查点 | 初始自动，此后用户显式创建。若需要无人值守回退，优先征求同意启用 Agent／级联前检查点，避免空闲过程制造历史噪声。 | 仅自动触发策略，不阻塞 Git 历史。 |
| 第一批有完整 schema 的模型 | 优先审核内置子集，其他显示 schema 不可用；未经验证的插件模型无法生成。 | 模型可用范围及验收样本。 |
| 画布插件与序列导出 | 保留 provider/tool 插件和现有导出；专用画布扩展、粗剪序列另行确定权限和格式。 | 不改变核心语义交付。 |

## 实施计划

基线为 `c90e88e`。表中路径相对仓库根。测试路径标「新增」的随任务创建。每项仅拥有对应文件；后续重用共享入口的任务在依赖项结束后才能编辑。同一阶段依赖不同、文件无重叠的任务可并行。最终 cutover 一起启用新格式。

| 阶段／任务 | 难度与依赖 | 文件所有权及交付 | 独立验证 |
|---|---|---|---|
| 0A LLM 编辑评测 | 简单；无依赖 | 新增 `docs/migration/evals/project-model/fixtures.json` 与 `docs/migration/evals/project-model/results.md`，同语义样本、评分、版本和选择结论。 | 复跑冻结的 24 项工作，提交两种模型/三次重复的分项失败率，完成格式签字。 |
| 1A 核心格式 | 难；0A 前仅使用抽象样本 | `Cargo.toml`、`Cargo.lock`、新增 `crates/project-model/Cargo.toml`、`src/project_model.rs`、`src/schema.rs`、`src/contracts.rs`（同 crate）。登记依赖、清单、XML、结果清单与源位置。 | `cargo test -p project-model --test formats`（新增 `crates/project-model/tests/formats.rs` 及 `tests/snapshots/` 中该测试快照）。 |
| 1B DSL | 难；1A | `Cargo.lock`，新增 `crates/project-model/src/syntax.rs`、`tests/reference_language.rs`、`tests/reference_examples.json`、`benches/references.rs`、`fuzz/Cargo.toml`、`fuzz/fuzz_targets/references.rs`（同 crate）；接线拥有 `crates/project-model/src/project_model.rs` 与其 `Cargo.toml`。 | `cargo test -p project-model --test reference_language`；`cargo bench -p project-model --bench references`；从 fuzz 根运行 `cargo fuzz run references`。 |
| 1C Markdown | 难；1B | `Cargo.toml`、`Cargo.lock`、`crates/text/Cargo.toml`、`crates/text/src/text.rs`、`crates/text/src/contracts.rs`、新增 `crates/text/src/markdown.rs`；按原文坐标解析文档，固定使用与 rich-text 同版的 CommonMark。 | `cargo test -p text`，单测覆盖 front matter 和代码跳过。 |
| 2A 工作区事务 | 难；1A | `crates/workspace/src/{workspace,files,operations,contracts,watch}.rs`，新增 `crates/workspace/src/journal.rs`、`crates/workspace/tests/project_journal.rs`。实现稳定目录清单、提交、修订、恢复和故障注入。 | `cargo test -p workspace --test project_journal`，覆盖同步、重启和外部替换。 |
| 2B 本地 Git | 难；2A、1C（锁文件顺序） | `Cargo.toml`、`Cargo.lock`、`crates/workspace/Cargo.toml`、`crates/workspace/src/{workspace,contracts,watch}.rs`，新增 `crates/workspace/src/repository.rs`、`crates/workspace/tests/project_repository.rs`。 | `cargo test -p workspace --test project_repository`，在无 Git PATH 的三系统运行 init/commit/history/restore blobs 与外部锁测试。 |
| 2C 表格、图与索引 | 难；1B、1C | `crates/project-model/src/{project_model,contracts}.rs`，新增同 crate 的 `src/{compiler,graph,language}.rs`、`tests/compile_policy.rs`、`benches/semantic_snapshot.rs` 和对应策略快照。 | `cargo test -p project-model --test compile_policy`；`cargo bench -p project-model --bench semantic_snapshot`。 |
| 2D 媒体事实 | 难；1A | `crates/media/src/{media,playback,contracts}.rs`、`crates/media/src/playback/{macos,windows,linux}.rs`，新增 `crates/media/tests/semantic_media.rs`。 | `cargo test -p media --test semantic_media`，各平台真夹具和假后端。 |
| 2E Provider | 难；2C | `crates/providers/src/{providers,contracts,text_config,text,media,builtin,template}.rs`、`crates/providers/src/model_catalog.json`，新增 `crates/providers/tests/semantic_requests.rs`。 | `cargo test -p providers --test semantic_requests`，目录与中立片段适配。 |
| 2F 画布 | 难；1B | `crates/canvas/src/{canvas,contracts,document,clipboard,session,structure,layout,query}.rs`，新增 `crates/canvas/tests/semantic_canvas.rs`。验证新文档并产生布局及视图补丁。 | `cargo test -p canvas --test semantic_canvas`。 |
| 3A App 项目装配 | 难；2A、2B、2C、2D、2F | `Cargo.lock`、`crates/app/Cargo.toml`、`crates/app/src/{app,contracts,runtime,project,project_checks,project_library,project_overview,watcher,documents,operations,platform_entry,save,canvas_slot,text_search}.rs`、`crates/app/src/adapters/{project_clone,project_export}.rs`，新增 `crates/app/src/{semantic,project_history,project_transaction,project_trash}.rs` 与 `crates/app/tests/semantic_transactions.rs`。以 workspace 端口接事务、监视、历史、盘点、初始化和恢复。 | `cargo test -p app --test semantic_transactions`；注入 Git／媒体保留冲突，关闭画布改名，版本事件与重放。 |
| 3B 生成和回收接线 | 难；3A、2E | `crates/app/src/{contracts,canvas_run,media_generation,tasks,asset_library,project_trash,platform_entry}.rs`、`crates/app/src/adapters/{media_checkpoint,media_provider_plugin,task_checkpoint_sink}.rs`；新增 `crates/app/tests/semantic_generation.rs`。 | `cargo test -p app --test semantic_generation`，假 provider、take 归属、两种级联和回收时机。 |
| 3C Agent 接线 | 难；3B、2C | `crates/app/src/{adapters,agent_queries,contracts}.rs`、`crates/app/src/adapters/{execution_host,tool_provider,canvas_tools,session_store,attachment_store}.rs`，新增 `crates/app/src/adapters/semantic_tools.rs`；`crates/agent/src/{contracts,turn,context,attachments,execution,patch}.rs`；新增 `crates/app/tests/semantic_agent.rs`。 | `cargo test -p app --test semantic_agent`，原字节验证、修订冲突、上下文和工具结果。按 App 契约接线文件诊断与符号提及。 |
| 4A 工作区与共享输入 | 难；3A、3B、3C | `crates/ui/src/{ui,document,canvas,agent,design}.rs`、`crates/ui/src/shell/{root,menu_and_window,command_palette}.rs`、`crates/ui/src/workspace/workspace.rs`、`crates/ui/src/state/app_state.rs`、`crates/ui/src/document/panel.rs`、`library/rich-text/src/{contracts,editor,document}.rs`、`docs/design/COMPONENTS.md`、`crates/ui/src/agent/{composer,transcript}.rs`、新增 `crates/ui/src/workspace/{semantic_library,semantic_inspector,project_history,project_trash}.rs` 和 `crates/ui/src/design/mention_picker.rs`。覆盖历史、实体库、停靠 Inspector 和所有提及编辑器。 | 新增 `crates/ui/tests/semantic_workspace.rs`，`cargo test -p ui --test semantic_workspace`，测布局、交互及 IME。 |
| 4B 画布接线 | 难；4A、3B | `crates/ui/src/canvas/{panel,projection,nodes,node_card}.rs`、`crates/ui/src/canvas/nodes/{basic,generation,media_nodes,scene_nodes,truman_map}.rs`；新增 `crates/ui/src/canvas/nodes/semantic.rs`、`crates/ui/tests/semantic_canvas.rs`。 | `cargo test -p ui --test semantic_canvas`，验收布局、角色选择、复用挂载、状态与运行面板。 |
| 4C 本地化和快照 | 简单；4A、4B | `resources/i18n/{en,zhCn}.json`、`crates/ui/examples/ui_snapshot.rs`。补文案和界面夹具入口。 | `cargo test -p ui --test style_hygiene --test i18n`；按 UI 指南生成工作区、B2、Inspector、库、历史和回收站快照。 |

每阶段运行仓库规定的 `cargo fmt --check`、`cargo clippy --workspace --all-targets --all-features -- --deny warnings` 和相应测试，最终 `cargo test --workspace`。评测和实施新增工具按独立验收文件接入，运行前检查磁盘，验证后按工作区规则清理构建输出。

### 切换时删除的旧路径

- `canvas/src/document.rs` 旧标记无版本接收、`parse_legacy_json` 宽容解析；`session.rs` 局部 undo/redo 栈；`structure.rs` 的 `canvasGroup` 持久值；`clipboard.rs` 中旧 `referenceOrder`、`promptModel`、`mediaTask` 和节点目录搬运逻辑。
- 删除 `remote-textNode`（文本/生成双用途）、`remote-llmNode` 旧显示、`remote-imageGenerationNode`、`remote-videoGenerationNode`、`remote-audioGenerationNode` 及 `remote-imageNode`／`remote-videoNode`／`remote-audioNode` 旧 discriminator。 `remote-frameAnalysisNode` 不再作为画布运行节点，分析保留在媒体工具。`remote-trumanMap` 切换到新的 scene 指针，保留卫星编辑能力。
- `app/src/canvas_run.rs` 的旧 `text_request`、`media_request`、`pending_media_task` 和按画布打开恢复的 `resume_pending_node_tasks`，以及根据端口值反推生成输入的分支。`platform_entry.rs`、`asset_library.rs`、`agent_queries.rs` 不再创建、解析或注入画布节点的 `textSnapshot`、`textPath`、`outputs` 和节点私有 `assets/<node-id>/`。
- `app/src/media_generation.rs` 和 `adapters/media_provider_plugin.rs` 的全局 `MEDIA_TASKS_V2_DIR`、旧路径和版本回落（`legacy_task_paths`、`adapt_legacy_v1_record`、`extract_legacy_provider_and_model`），`adapters/media_checkpoint.rs` 的旧 blob 恢复；用授权项目 checkpoint 替换全局根。`app/src/save.rs` 的按画布撤销入口改到项目栈。删除对旧项目会话文件的只读回落。
- 草稿、提升、跨项目草稿降级、草稿引用诊断和 `PromoteDraft` 不进入新 schema。画布只有 `ref`，不保存 `cachedPath`、`rootKind`。
