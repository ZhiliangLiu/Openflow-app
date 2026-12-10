# `project-model`

> 优先级 P0 · 负责人未分配 · 业务 crate · 路径 `crates/project-model/`

## 决策摘要

本节集中列出关键决策和待签字问题。正文各节是这些决策的规格。

### 关键决策

| # | 决策 | 理由 |
|---|---|---|
| 1 | 项目根目录就是一个 Git 仓库，文本文件是唯一的真值。实体和生成节点用 XML，每个文件一个对象；剧本、分镜、设定用带 YAML front matter 的 Markdown；画布 JSON 只存视图。 | Agent 可以直接编辑这些文件，也能 diff 和恢复。画布只是视图，不再承载数据。 |
| 2 | 负责人决定（Q5）：拒绝原地打开旧项目和旧画布；应用不运行旧格式转换器。用户可以通过随应用发布的 [AI 迁移指南](#旧项目的-ai-迁移) 把可迁内容带入新项目，来源只读。 | 模型负责解释旧文件，应用维护授权和写入边界。 |
| 3 | 没有草稿。新建对象立即写入文件；文本字段在空闲约 300 ms 或失焦时落盘，界面先改内存。 | 单个小文件的原子写在后台完成，预算见[验收与测试](#验收与测试)。 |
| 4 | 每个项目一个撤销栈。一次用户手势是一步，一个 Agent 回合内的全部文件写入合成一步。多文件提交经 `.openflow/journal/` 预写日志。外部编辑器、shell 和 Git 的改动不进栈。 | 画布、文档和 XML 撤销行为一致。外部改动无法可靠逆转，所以不进栈。 |
| 5 | 引用是一门小型 DSL：`@{root/member#selector}`。`/` 只寻址文件中声明的成员，`#` 只用于内置选择器。语法是 LL(1)，单遍扫描，不回溯。AST 小而带区间。语言服务在进程内实现，不启动 LSP 进程。 | 准确性和解析速度优先。补全、hover、改名都需要知道每一段的区间。 |
| 6 | 同一个引用按出现位置编译。纯函数 `reference_effect` 决定输出文本、绑定的槽位和回退方式。策略表就是规范，用 `insta` 快照测试。 | 满足上下文相关编译的要求，预览和实际请求出自同一处。 |
| 7 | Agent 用现有文件工具直接编辑文件。应用从不改写 Agent 刚写入的字节。写入后在同一回合返回诊断：行列、稳定码和修复建议。新增的工具只有 `semantic_query` 和 `semantic_rename`。 | 字符串替换编辑要求磁盘内容与 Agent 读到的一致。 |
| 8 | 机器状态不进 LLM 编辑的文件。输入摘要、take ID、候选和任务记录放在 `.openflow/tasks/`；Git 跟踪的 `results/` 只存采纳的结果。 | 避免 LLM 改坏或照抄哈希，也避免复制节点时连带占用对方的产出。 |
| 9 | 判断是否陈旧时不抽帧、不重读媒体。源文件 BLAKE3 哈希按 `(路径, 大小, mtime)` 缓存，指纹按成员做 Merkle 组合。 | 改摘要或改无关变体不会让下游变旧，判断过程零解码。 |
| 10 | Git 用进程内 `gix`，用户不必安装 Git。负责人决定（Q2）：工作树有改动时，在每个 Agent 回合首次写入前、关闭项目时、进入空闲满 5 分钟时和启动级联前自动建检查点。用户也可手动创建。版本恢复是一次可撤销的项目事务，不做 reset 或 checkout。 | 不依赖外部运行时。撤销管会话内的细粒度操作，Git 管跨会话的持久历史。 |
| 11 | 被替换或移除的媒体移入 `.openflow/trash/`，保留 7 天，到期项在打开和关闭项目时清除。仍被任一符号、画布或当前 HEAD 引用的文件永不入站。 | 二进制不进 Git，需要单独的安全网。 |
| 12 | 画布只有 `ref`、`media`、`note`、`group`、`trumanmap` 五种节点，不保存连线。画布上的每条线都是语义依赖的投影，拖线就是写 `<inputs>`。 | 不再有外观相同、含义不同的「视觉线」和「数据线」。 |
| 13 | 实体在画布旁边创建和编辑。左栏「库」页签快速新建，右栏「Inspector／助手」页签停靠编辑，拖到画布即挂载。创建加挂载算一个撤销步骤。 | 不用模态框遮挡画布，960×700 下也能用。 |
| 14 | 负责人决定（Q1）：实体和生成节点使用 XML。Markdown + YAML 用于剧本等语义文档。 | [评测首轮](../evals/project-model/results.md)三种格式正确率并列，按规则保留 XML，且 XML 补丁更小。 |
| 15 | Openflow 采用 Apache-2.0。编辑器、补全、诊断、索引、监视、撤销和面板的实现参考 Zed `f15d484`（[对照表](#参考-zed-的实现)）。Zed 的相关 crate 几乎都是 GPL-3.0，只借鉴设计、自行实现；模糊匹配直接依赖 Zed 也在用的 `nucleo-matcher`（MPL-2.0）。 | 相同的 GPUI 技术栈和相同的问题，已有成熟答案；许可证限制了能复制的范围。 |
| 16 | 负责人决定（Q4）：跨项目粘贴支持纯文本和媒体文件。粘贴 `ref` 卡时提示引用只在来源项目内解析，并拒绝粘贴。 | 地址依赖来源项目的符号。 |
| 17 | 负责人决定（Q6）：全景、布光、多角度预览是 image-gen Inspector 工具。采纳的取景图写到 `media/imports/`，并加进该节点的 `<inputs>`。 | 工具直接为图像配方提供输入。 |
| 18 | 每个项目的根目录有唯一的 `openflow.toml`，保存稳定项目 ID、元数据和创作默认值；项目内的本地界面状态存入 `.openflow/state.json`。 | 移动项目保留身份，日常导航和视口调整不产生 Git 差异。 |
| 19 | 负责人决定（Q3）：首批完整参数 schema 覆盖内置 adapter 的模型。缺少已声明 schema 的模型禁止生成，界面显示「参数规格不可用」。 | 按可验证的模型契约构建请求。 |
| 20 | 负责人决定：每个实体恰有一个 `id="default"` 的基础变体。裸引用等价于显式引用基础变体。不提供「设为默认」。 | 引用身份固定，增删备选变体不改变已有依赖；交换 ID 会让全项目引用改写。 |
| 21 | 负责人决定：视频产出、实体的视频媒体和原始视频路径统一支持 `#first`、`#last`，包括结构输入。 | 选择器跨来源使用同一显示帧语义。 |
| 22 | 对象以 ASCII `id` 标识，以项目内容语言的 `name` 显示。别名只加入查找索引。 | 文件路径跨平台稳定，提示词不会因搜索别名变化而改变。 |
| 23 | 名称转 ID 时，汉字用拼音，其余文字转写为 ASCII；无有效词时生成类别前缀和短随机 ID。 | 创建过程连续，常见名称仍产生可读地址。 |
| 24 | 引用 Chip 一次按键删除，部分选择自动扩到整个引用。 | 每个可见 Chip 对应一个撤销动作，避免删除半段源码。 |
| 25 | 编辑器默认呈现名称，提供独立的「显示源码」切换。 | 用户可以在保持同一编辑缓冲的情况下检查或编辑准确地址。 |
| 26 | 剪贴板公开名称文本，私有格式保留源码和来源项目 ID。 | 粘贴到其他应用时易读，同项目粘贴保留引用。 |
| 27 | 查找默认匹配显示名称，可切换至源码；文本替换跳过引用区间。 | 用户能找到看到的文字，也能查找准确地址，且替换不会破坏引用。 |
| 28 | 清单的模型默认值表命名为 `[model_defaults]`。 | 名称自带用途，与 `[creative_defaults]` 并列时一眼可分。 |
| 29 | XML 属性名一律小写连字符，`params` 中的创作覆盖写作 `aspect-ratio`、`resolution`、`fps`、`language`，参数 schema 用同一拼写声明键。 | 每种文件只有一种拼写约定，LLM 不必猜下划线还是连字符。 |
| 30 | 应用代建的项目目录、克隆目标和建议的项目包文件名使用名称生成的 ASCII 短名（同一转写规则，同目录冲突加后缀）；UUID 只在清单中标识项目。 | 在 Finder、终端和 Git 中可读，仍避开 Unicode 文件名规范化差异。 |

### 待签字问题

| # | 问题 | 建议 | 影响 |
|---|---|---|---|
| Q7 | 许可策略只写明可以复制 Apache-2.0 和 MIT 代码，没有覆盖以未修改依赖形式引入的 MPL-2.0 crate。模糊匹配选用的 `nucleo-matcher 0.3.1` 是 MPL-2.0。 | 允许以未修改的 crates.io 依赖引入 MPL-2.0 crate，不复制其源码，在 `MIGRATION_PLAN.md` §3 写明。MPL-2.0 是文件级弱 copyleft，未修改时只需随分发提供许可和源码位置。若不允许，改为自行实现子序列打分，补全预算需重新验证。 | 阻塞 1A 锁定依赖；不阻塞其他任务。 |

## 职责

- 定义项目清单、实体和生成节点 XML、语义 Markdown、产出记录、画布视图协议与引用 DSL，提供增量的符号、引用和诊断索引。
- 按引用位置和模型能力编译提示词，输出与平台无关的槽位、媒体事实需求和输入指纹。
- 规划重命名和生成依赖。文件事务、视图、历史和运行由 `app` 统一协调。

## master 参考

| 路径及入口 | 保留的行为 | 替换的数据路径 |
|---|---|---|
| `packages/nodes/textNode/src/index.vue`，`generateText`、`textPath` | 编辑 Markdown、流式生成 | 改为 Markdown 文档和 text-gen 节点，移除画布文本快照和 `assets/<node-id>/content.md` 约定。 |
| `apps/server/src/utils/media/tasks.ts`，`start`、`status`、`cancel`、`wait` | 查询、取消和恢复已付费任务 | 改为项目内任务记录和显式采纳。 |
| `apps/server/src/agent/mentionSources.ts`，`queryMentionNodes`、`createCanvasMention` | 搜索、预览和引用项目素材 | 改为项目符号和媒体引用。 |

旧项目在登记和任何写入之前就被拒绝。脱敏旧样本用于拒绝测试、行为对照和 AI 迁移回放。

## 边界

`project-model` 只处理纯数据，不做 I/O。项目编辑、统一撤销、任务调度、快照和 Agent 装配归 `app`。文件授权、目录租约、修订、日志式发布、Git 操作和监视归 `workspace`。Markdown 源码定位归 `text`，媒体事实和提取归 `media`，模型参数规则和请求渲染归 `providers`。`canvas` 管理视图文档和布局命令，`ui` 经 `AppHandle` 编辑和呈现。

## 允许的依赖

内部依赖只有 `types` 和 `logging`。各业务 crate 之间经 `app` 交换值。下表的版本和许可于 2026-12-10 核对，引入前按 `MIGRATION_PLAN.md` §3 重新核对。

| 用途 | 选择 |
|---|---|
| XML | 使用锁文件中已有的 `roxmltree 0.21.2`，开启位置信息，关闭 DTD。规范输出用少量手写代码完成，结构固定，不另引入 `quick-xml`。[版本](https://docs.rs/crate/roxmltree/0.21.2) |
| Markdown 词法（仅 `text`） | 复用 `rich-text` 已经固定的 `markdown =1.0.0`（markdown-rs），使用与编辑器相同的 GFM 加 front matter 构造，读取带源码位置的 mdast，保证编辑器和索引对同一份文本的理解一致。front matter 原文用 `yaml-rust2 0.13.2` 的带位置事件读取，只接受受限的 YAML 子集。[发布与维护](https://docs.rs/crate/yaml-rust2/0.13.2) |
| 清单和索引 | 复用工作区已有的 Serde 和 TOML。快照用分桶的写时复制映射持有共享记录，按性能验收结果再调整。 |
| 模糊匹配 | `nucleo-matcher 0.3.1`，MPL-2.0，Zed 与 Helix 使用的已发布 crate，作为未修改的依赖引入（见 [Z3](#参考-zed-的实现)）。[版本](https://docs.rs/crate/nucleo-matcher/0.3.1) |
| 其他文字转写 | `deunicode 1.6.2`，BSD-3-Clause、纯 Rust。2026-12-11 核对上游未归档，约 95 星，最近推送 2025-04-27。1A 锁定依赖前复查维护状态，并在三平台用同一转写夹具。 [仓库](https://github.com/kornelski/deunicode) · [许可与版本](https://docs.rs/crate/deunicode/1.6.2/source/Cargo.toml) |
| 拼音 | 固定 `pinyin 0.11.0`，MIT 许可，无运行时依赖。只开启无声调读音功能。[发布记录](https://docs.rs/crate/pinyin/0.11.0) · [许可](https://docs.rs/crate/pinyin/0.11.0/source/Cargo.toml) |
| 指纹 | 使用官方 `blake3`，选 Apache-2.0 许可。锁文件中已有的 SHA-256 留给外部协议；项目内部冷读大媒体时，BLAKE3 的 SIMD 流式哈希更快。引入前用同一组冷读、热读样本对比吞吐和 CPU。[实现与许可](https://github.com/BLAKE3-team/BLAKE3) |
| Git（仅 `workspace`） | 进程内 `gix 0.91.0`，MIT 或 Apache-2.0，活跃维护的跨平台 Rust 实现。只开启本地对象、引用和索引所需功能，禁用系统 Git 配置发现、hooks、外部过滤器和网络传输。系统 Git CLI 更成熟，但需要额外的可执行文件，还要处理 Windows 上的安装发现、子进程和环境变量；进程内实现在机器没装 Git 时也能用。锁定版本前，在三个平台上无 Git 的环境中验证本地事务，并检查许可证、MSRV 和安全公告。[仓库与许可](https://github.com/GitoxideLabs/gitoxide) · [功能范围](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md) |
| 测试 | 复用锁文件中已有的 `insta`、`criterion`、`proptest`，另加 `cargo-fuzz` 入口。 |

## 设计

### 参考 Zed 的实现

Openflow 与 Zed 使用同一套 GPUI 技术栈，要解决的问题也相同。下表把本设计的子系统对应到 Zed 的 crate、模块和主要类型，供实现时查阅。核对的版本是 `zed-industries/zed` 的 `f15d484002262ecfe82c9c801a99a37d0dd0abd4`（2026-12-10），以及该版本固定的 `zed-industries/gpui` `72729192efec27c9f1072f5fba3c272dc38ee2fa`。许可证按各 crate 在该版本的 `Cargo.toml` 和 `LICENSE-*` 判断。

Openflow 采用 Apache-2.0。GPL 和 AGPL 代码只供设计参考，类型定义和测试也须自行编写。复制或改编 Apache-2.0、MIT 代码时，按 `crates/AGENTS.md`「Copied upstream code」保留上游许可和版权声明、随附的 NOTICE，注明上游路径、版本和 `verbatim` 或 `adapted`。Zed 使用的已发布 crate 能满足需要且许可允许时，直接作为依赖使用，不重写。

| # | 子系统 | Zed 对应（crate · 模块 · 主要类型） | 许可 | 采用或差异 |
|---|---|---|---|---|
| Z1 | `@` 引用选择器与补全菜单 | `agent_ui` · `completion_provider.rs` · `PromptCompletionProvider`（实现 `editor::CompletionProvider`），`mention_set.rs` · `MentionSet`；`acp_thread` · `mention.rs` · `MentionUri`；`editor` · `code_context_menus.rs` · `CompletionsMenu` | 仅参考设计 (GPL/AGPL)：均为 GPL-3.0-or-later | 采用：每次按键在已取回的候选上重新过滤，不重新查询；菜单旁显示预览；选中后插入一个可整体移动和删除的提及。差异：Zed 把提及的身份存在编辑器之外的 `MentionSet` 里；Openflow 的提及就是源码中的 `@{…}` 文本本身，因为文件由 LLM 和外部工具直接编辑，不能依赖隐藏状态。 |
| Z2 | 引用 Chip 与锚点标签的显示 | `editor` · `display_map/crease_map.rs` · `Crease`、`CreaseMap`；`display_map/fold_map.rs` · `FoldPlaceholder`；`display_map/inlay_map.rs` · `InlayMap` | 仅参考设计 (GPL/AGPL) | 采用 crease 的思路：源文本不变，显示层把一段区间折叠成自定义渲染；光标遇到 Chip 整体跳过，退格整体删除，复制得到原文。标题锚点 `{#id}` 同样按 crease 显示为只读标签。Openflow 不需要 inlay（显示源文本中不存在的内容）。 |
| Z3 | 模糊匹配 | `fuzzy` · `strings.rs` · `match_strings`、`StringMatchCandidate`，`char_bag.rs` · `CharBag`；`fuzzy_nucleo`，包装已发布的 `nucleo-matcher 0.3` | `fuzzy`、`fuzzy_nucleo` 仅参考设计 (GPL/AGPL)；`nucleo-matcher 0.3.1` 为 MPL-2.0，可作为未修改的依赖使用 | 采用：直接依赖 `nucleo-matcher 0.3.1` 做子序列打分，不手写匹配器。名称、全拼、首字母三个字段分别打分取最高，再按前缀和整词命中加权。`CharBag` 式的字符集预过滤在 5k 符号规模下按基准决定是否需要。 |
| Z4 | 诊断的存储与显示 | `language` · `diagnostic_set.rs` · `DiagnosticSet`、`DiagnosticEntry`、`DiagnosticGroup`、`Summary`；`diagnostics` crate 的项目诊断视图 | 仅参考设计 (GPL/AGPL) | 采用：每个文件的诊断按区间排序存放；一个主诊断带若干相关位置组成一组（例如 `ref.root_ambiguous` 附候选文件）；按严重度预先计数供状态栏使用。差异：Zed 用随编辑移动的 anchor，Openflow 用 UTF-8 字节区间加文件修订，因为文件可能被外部进程整体替换，修订变化后重新计算。 |
| Z5 | LSP 形状的语言服务 API | `project` · `lsp_store.rs` · `LspStore`；`lsp` crate，使用已发布的 `lsp-types` | `project`、`lsp` 仅参考设计 (GPL/AGPL)；`lsp-types` 为 MIT，已在锁文件中（0.97.0） | 进程内 API 使用自己的类型（UTF-8 字节区间、无 JSON-RPC）；以后的 `openflow-lsp` 适配器用 `lsp-types` 做转换，不在核心中引入。 |
| Z6 | 项目索引与不可变快照 | `worktree` · `worktree.rs` · `LocalWorktree`、`Snapshot`、`LocalSnapshot`、`BackgroundScanner`、`UpdatedEntriesSet`；`sum_tree`（gpui 仓库）· `SumTree` | `worktree` 仅参考设计 (GPL/AGPL)；`sum_tree` 可复制/改编 (Apache-2.0) | 采用：后台扫描器维护快照，事件携带变化路径集合，UI 持有不可变快照的廉价克隆，渲染时不加锁。快照的结构共享先用分桶写时复制映射；如果 5k、30k 的增量预算达不到，再引入或改编 `sum_tree`。 |
| Z7 | 文件监视 | `fs` · `fs.rs` · `Fs`、`Watcher`、`PathEvent`、`RealFs`、`FakeFs`；`worktree` · `BackgroundScanner::process_events` | 仅参考设计 (GPL/AGPL) | 采用：事件只当作提示，总是重读字节核对修订；溢出或无法定位时整体重扫（`workspace` 已有 `RescanRequired`）；测试用可注入事件的假文件系统。差异：继续使用 `workspace` 现有的监视实现和锁文件中的 `notify 9.0.0`。 |
| Z8 | 撤销与事务 | `text` · `text.rs` · `History`、`Transaction`、`HistoryEntry`（`group_interval` 300 ms），`undo_map.rs` · `UndoMap`；`multi_buffer` · `transaction.rs` · 跨缓冲区的 `History` | 仅参考设计 (GPL/AGPL) | 采用：连续编辑按 300 ms 间隔合并为一步（与本设计的落盘间隔一致）；一个事务可以跨多个缓冲区，对应本设计的跨文件事务。差异：Zed 用 CRDT 操作计数实现任意顺序撤销；Openflow 的文件可能被外部进程整体改写，无法维护 CRDT，因此用带预期原文的补丁，冲突时整步不执行。 |
| Z9 | 停靠栏与面板 | `workspace` · `dock.rs` · `Dock`、`DockPosition`、`Panel`、`PanelHandle`、`PanelSizeState`、`PanelButtons` | 仅参考设计 (GPL/AGPL) | 采用：每个面板单独记忆尺寸（对应库页签的独立宽度）；同一停靠位放多个面板，用按钮或页签切换（对应右栏的 Inspector／助手）。差异：沿用 Openflow 现有的 `AppSplit` 和 `fit_side_panels`，不引入 Zed 的 dock。 |
| Z10 | 搜索列表 | `picker` · `picker.rs` · `Picker`、`PickerDelegate` | 仅参考设计 (GPL/AGPL) | 采用 delegate 分离：匹配逻辑与列表渲染分开，列表只渲染可见项。用于库搜索和重新链接的候选列表。 |
| Z11 | Git | `git` · `repository.rs` · `GitRepository`（系统 Git CLI 与 `git2`） | 仅参考设计 (GPL/AGPL) | 差异：Openflow 用进程内 `gix`，不依赖系统 Git，见[允许的依赖](#允许的依赖)。 |
| Z12 | GPUI 与通用工具 | `gpui`（gpui 仓库）；`util`、`collections` | 可复制/改编 (Apache-2.0) | Openflow 使用 `gpui-kit 0.12` 发行版。需要的通用功能标准库和现有依赖已经覆盖，目前不复制这些 crate。 |

### 项目目录和清单

```text
.git/
.gitignore
openflow.toml
entities/**/<id>.xml
nodes/**/<id>.xml
docs/**/<id>.md
results/<node-id>.json          媒体产出
results/<node-id>.md            文本产出
canvases/**/<id>.json
scenes/<scene-id>/scene.json    TrumanMap 场景，格式归 trumanmap 模块
media/imports/
media/outputs/
.agent/                         项目指令和技能，Git 跟踪
.openflow/state.json
.openflow/cache/
.openflow/tasks/
.openflow/sessions/
.openflow/attachments/
.openflow/journal/
.openflow/trash/
```

新建项目只能选授权的空目录。应用建立固定目录、Git 仓库和初始提交，全部成功后才登记项目。创建过程分阶段记录：失败后可以重试，或只清理本次创建、且文件身份未变的内容；目录里出现陌生内容时保留并报告。打开已有目录时，要求有效清单和位于同一根目录的仓库；拒绝旧格式、裸仓库、外部 Git 目录和 Git 链接工作树。实体、生成节点、文档、画布目录都允许递归子目录。应用新建的对象文件以 ID 命名。修改显示名只写定义字段；改 ID 的事务同步修改文件名与所有使用处。手动移动文件或改外部文件名不影响文件内 ID。

#### `openflow.toml`

应用创建的项目在根目录恰有一份 `openflow.toml`，它既是项目标记，也是项目元数据的唯一来源。打开时校验根文件及同一目录的 Git 仓库；子目录中的同名文件不参与项目发现。以下是包含所有键的规范例子。

```toml
schema_version = 2
id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
name = "客栈"
aliases = ["The Inn"]
description = "一段发生在雨夜客栈的故事。"
cover = "media/imports/cover.png"
created_at = "2026-12-10T09:30:00Z"
created_with = "0.1.0"

[creative_defaults]
aspect_ratio = "16:9"
resolution = "1080p"
fps = 24
language = "zh-CN"

[model_defaults]
text_provider = "studio"
text_model = "script-preview"
image_provider = "studio"
image_model = "poster-preview"
video_provider = "studio"
video_model = "video-preview"
audio_provider = "studio"
audio_model = "voice-preview"
```

新建时使用以下键序和 LF 换行，文件末尾一个换行。交互式修改只替换目标字段。表中的「用户、Agent」表示用户通过项目属性编辑，也允许 Agent 在受管文件写队列内修改；「应用」表示用户和 Agent 对该字段没有写权限。

| 键 | 类型与约束 | 必填 | 新建默认 | 写入者 |
|---|---|---|---|---|
| `schema_version` | 整数，当前为 `2` | 是 | `2` | 应用 |
| `id` | 小写、带连字符的 UUID v7 | 是 | 创建时生成 | 应用 |
| `name` | 非空字符串，项目内容语言 | 是 | 由用户填写 | 用户、Agent |
| `aliases` | 字符串数组，见[对象标识与显示名](#对象标识与显示名) | 否 | 省略 | 用户、Agent |
| `description` | UTF-8 字符串 | 否 | 省略 | 用户、Agent |
| `cover` | 项目相对图像路径，限 `media/imports/` 或 `media/outputs/` | 否 | 省略，首页用项目 ID 生成封面 | 用户、Agent |
| `created_at` | 字符串，RFC 3339；应用写 UTC `Z` | 是 | 创建时刻 | 应用 |
| `created_with` | 字符串，创建时的应用版本号 | 是 | 当前应用版本 | 应用 |
| `creative_defaults` | 表，包含下面四个键 | 是 | 创建表单预填 | 用户、Agent |
| `creative_defaults.aspect_ratio` | 字符串，两个正整数以 `:` 分隔 | 是 | `"16:9"` | 用户、Agent |
| `creative_defaults.resolution` | 字符串，短边像素档位，正整数加 `p`，如 `"1080p"` | 是 | `"1080p"` | 用户、Agent |
| `creative_defaults.fps` | 正整数，帧/秒 | 是 | `24` | 用户、Agent |
| `creative_defaults.language` | 字符串，BCP 47 内容语言标记，如 `"zh-CN"` | 是 | 创建表单预填当前界面语言，可改 | 用户、Agent |
| `model_defaults` | 模型默认值表，包含零组或多组 provider 与 model | 否 | 省略 | 用户、Agent |
| `model_defaults.text_provider` | 非空字符串，文本 provider ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.text_model` | 非空字符串，文本 model ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.image_provider` | 非空字符串，图片 provider ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.image_model` | 非空字符串，图片 model ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.video_provider` | 非空字符串，视频 provider ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.video_model` | 非空字符串，视频 model ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.audio_provider` | 非空字符串，音频 provider ID | 成对 | 省略 | 用户、Agent |
| `model_defaults.audio_model` | 非空字符串，音频 model ID | 成对 | 省略 | 用户、Agent |

**校验。** 拒绝未知键、未知版本、重复键、错误类型、缺失必填键和不完整的模型对。诊断返回路径、行列、UTF-8 字节区间、稳定码和可执行的修正说明。未知键定位到键，非法值定位到值，成对缺失定位到现有的另一半，缺少必填键定位到所属表的插入处。无效清单不登记也不启动生成；已打开的项目可用上次有效元数据展示，同时保留原文与诊断。兼容性只依据 `schema_version`；`created_at` 和 `created_with` 仅供查看。版本 2 的清单、画布、产出记录同步升级。凭据、端点和用户设置不进清单。

**身份与副本。** 最近项目登记、本地项目状态和任务记录使用 `id` 关联，登记中的授权目录只用于定位和租约。创建时应用分配一次 ID，失败重试沿用本次分配。同一目录的等价路径按文件系统身份合并。打开时若同一 ID 已登记在另一条路径，展示两个位置并提供「作为副本打开」。确认后取得新目录的编辑租约，并重新验证清单和目录版本。若副本含未完成的 WAL，要求先在原项目完成恢复再复制；副本不会重放原项目的事务。其余情况以预期修订替换该目录清单的 ID，然后用新 ID 登记；原登记与目录保留，其他元数据沿用。新 ID 对应的本地状态从默认值开始。复制来的旧任务仍可留在磁盘，不恢复、采纳或继续提交。若原路径已不可用，可明确选择「重新定位原项目」，在核对 ID 后更新原登记并保留身份。取消时不写入任何目录。历史恢复和 Agent 编辑保留 `id` 与创建来源字段；检测到外部篡改身份时停止按原会话写入并给出 `manifest.identity_changed`。

**本地状态。** 应用通过 `workspace` 原子写入已忽略的 `.openflow/state.json`。记录当前 `project_id`、上次打开的画布、各画布的视口、面板宽度与当前页签、打开的文档页签、各编辑器的源码模式以及本地回收站和评测设置。文件缺失、内容损坏或 ID 不匹配时从默认状态打开；损坏文件保留并提示。视口、面板状态和相关设置的修改不触发项目撤销、Git 检查点或语义索引刷新。回收站文件与任务记录仍分别保存在其目录。

初始 `.gitignore` 的完整内容如下，扩展名模式用字符组匹配大小写，因为 Linux 上的 Git 默认大小写敏感：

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

不忽略 `.ts`：它同时是 MPEG-TS 和 TypeScript 的扩展名，而项目媒体本来就在被忽略的 `/media/` 里。这份列表与媒体导入、产出的扩展名表做一致性测试。应用自己暂存提交时，只收录受管目录中的项目文本以及 `.gitignore`、`openflow.toml`、`.agent/`，并检查扩展名、UTF-8 和大小上限，所以即使外部改了忽略规则，应用提交也不会带进二进制。

所有读写都经过 `workspace`。拒绝符号链接、Windows reparse point、越界路径、保留文件名和大小写冲突。语义文本为 UTF-8，可以带 BOM，每个文件最多 2 MiB，front matter 最多 16 KiB。

某个文件解析失败时，快照保留它上一次有效的解析结果，供显示、补全和引用解析使用，同时给该文件标上定位诊断。依赖这个文件的节点不能编译和运行，状态显示「上游源文件有错误」。这样，一次临时的语法错误不会让整个项目的引用断开或批量变旧。没有过有效版本的文件只产生诊断。

### 对象标识与显示名

`id` 用于唯一性、寻址、文件命名与解析；`name` 用于显示和编译输出。每个项目、实体、变体、媒体绑定、生成节点、文档、可引用章节、时间标记和画布使用两者。名称使用清单 `creative_defaults.language` 指定的项目内容语言，可手动输入任意 Unicode 文本。应用不判断语言、不翻译内容。名称及别名是单行纯文本，禁止控制字符；其中的 `@{…}` 按字面显示。切换界面语言只影响 `t!` 管理的界面词汇；调整项目内容语言时保留已有名称。媒体绑定的 `name` 可省略，显示和显式 `#name` 回退到该绑定的 ID。

| 对象 | ID 与名称位置 | 别名位置 |
|---|---|---|
| 项目 | `openflow.toml` 的 UUID v7 及 `name` | `aliases` 字符串数组 |
| 实体、变体、媒体绑定、生成节点、时间标记 | 各 XML 元素的 `id` 与 `name` 属性，媒体的 `name` 可省略 | 元素内重复的纯文本 `<alias>`，保持用户输入顺序 |
| 文档 | YAML front matter 的 `id` 与 `name` | `aliases` 字符串列表 |
| 文档章节 | 标题末尾的 `{#id}` 与去掉锚点的标题正文 | front matter 的 `section_aliases`，按章节 ID 映射到字符串列表 |
| 画布 | JSON 根的 `id`、`name` | JSON 根的 `aliases` 字符串数组 |

别名允许不同语言，每对象最多 8 条，每条去掉头尾空白后需为 1–64 个 Unicode 标量，拒绝控制字符和同对象内的重复值。为比较重复和搜索，文本做 NFC 规范化与 Unicode 小写化；存储和显示保留用户文本。不同对象可以重名。同一类别出现相同名称、相同别名或名称撞到别名时，发出 `identity.duplicate_search_name` 信息诊断，附双方定义及 ID。别名值或列表超限时给出 `identity.invalid_alias`。根按项目内同类别比较，项目按已授权登记缓存比较；成员在同一归属的同类集合内比较。缺失的可选媒体名称以 ID 作界面回退，不参与名称重复检查。诊断不阻止使用；搜索保留所有候选。Agent 先以名称或别名查询，再选择唯一的 ID 写引用。改变名称或别名从不重写引用。

项目 ID 单独采用 UUID v7，其他语义对象 ID 匹配 `[a-z][a-z0-9_-]{0,63}`。实体、生成节点和文档根共用一个项目级命名空间；变体、媒体绑定、章节和标记在其所属对象内唯一，画布 ID 在项目的画布中唯一。保留的 `default` 仅用于基础变体，应用不把它当备选 ID 发放。应用制作的实体、节点、文档和画布使用 `<id>.<扩展名>`；固定的清单文件仍叫 `openflow.toml`。应用代建的项目目录（例如克隆目标）和建议的项目包文件名使用名称按下文规则生成的 ASCII 短名，在目标父目录内冲突时加后缀；用户选择的既有授权目录保留其路径（决策 30）。对文件名大小写、平台保留名和路径冲突执行工作区统一校验。

**生成 ID。** 用名称生成一次初始建议。汉字采用 `pinyin` 的无声调首读音，同词组音节连写。其他可识别文字用 `deunicode` 转为 ASCII；按词分组，以连字符合并并小写化。丢弃非字母数字形成的空词；首字符为数字或遇到保留文件名时加类别前缀。转写失败或没有有效词时，以 `<category>-<short random>` 生成 ID，随机部分为 8 位小写 Base32。最终最多 64 字节，冲突时为 `-2`、`-3` 等后缀预留空间，同一项目写队列分配。显示名修改后保持 ID。补全、库、文件树、画布列表和 `semantic_query` 共用索引，按原名、拼音或转写全拼、首字母、别名及 ID 匹配；结果展示名称在主行，ID 在次行。

### 旧项目的 AI 迁移

应用遇到旧项目时拒绝登记和原地打开。错误对话框提供「用 AI 迁移到新项目」。用户选择有写入权限的空目标目录，应用创建独立的新项目，再启动载入迁移指南的 Agent 回合。会话只获旧项目根目录的只读授权以及新项目的既有编辑权限。任何旧项目租约、写入、删除、设置更新或初始化都不执行。若命令沙箱无法保证来源只读，则该回合只提供能按根校验权限的文件工具。取消后保留已写入的新项目，用户可继续该会话；来源内容保持原样。

指南作为内置 Agent 技能随应用打包，源文件为 `resources/skills/project-migration/SKILL.md`。Openflow 启动迁移回合时直接加载它，用户也可以将这份 Markdown 交给只读访问旧目录、可写新项目的外部 Agent。应用负责权限、项目初始化和新格式的事务校验；旧文件的识别、字段映射和缺项报告由 Agent 依照指南完成。

指南必须覆盖以下映射。

| 旧项目来源 | 新项目交付 |
|---|---|
| `canvases/*.json`、旧版本根目录及子目录的画布、`remote-*GenerationNode` | 为可解释的配方创建新生成节点，保留可核实的提示词和模型参数，旧标记的 `label` 迁为 `name`，缺失时由 Agent 根据用途填显示名。把有明确数据含义的连线改为结构输入或提示词引用。画布保留位置和分组，以 `ref` 挂载新语义对象，纯媒体仍用 `media`。 |
| 人物、场景、道具等参考节点或文本 | 证据充分时建立实体，基础外观用 `id="default"`，其余外观使用显式变体 ID。不能确认归类的内容保留为文档素材，并在报告里注明。 |
| `assets/<node-id>/content.md`、文字节点中的同义正文 | 以 Markdown 文档和 front matter 保留剧本、分镜、设定和笔记；生成配方拆成文本生成节点。无实际文件时只采信可核实的内联文本。 |
| `assets/<node-id>/` 及画布引用的可读媒体 | 把已验证的源媒体复制到 `media/imports/`，重写绑定和原始媒体引用。新路径冲突时分配唯一安全路径，保留来源与目标映射。 |
| 已落盘的已选产出、配置目录旁的全局 `mediaTasks/workspace<hash>/task<id>.json` | 已选文本或媒体能和目标配方唯一对应时，Agent 提供已导入的文件和节点映射。用户确认后，`app` 用受管采纳事务写 `results/`；媒体由导入副本另存到 `media/outputs/`，文本写成产出正文。把结果标为未验证，不恢复远端任务。全局任务文件不属于旧项目根的授权范围，用于说明遗失的任务历史，在报告中列明。 |

凭据、端点、外部或越界路径、运行中或未确认的付费任务、平台会话、未知插件私有状态和无法还原数据语义的视觉连线均列入迁移报告。缺少文件、ID 冲突和无法推断的连接指出原位置及拟采取的处理；用户确认后可保留原始文本摘录或跳过。指南要求汇报成功、遗漏、需要用户处理的条目，避免编造资产、恢复付费任务或生成新付费产出。

回合结束前，使用新项目的语义诊断核验所有受管文件，确认每条媒体引用解析到已授权且存在的文件。只有诊断清洁、媒体全部可解析且用户确认剩余遗漏时，调用现有项目检查点操作提交新项目。录制回放以脱敏旧项目为来源，对比来源全树的文件和字节，验证新项目的引用、采纳结果和检查点。指南及录制回放由实施任务 4F 交付。

### 实体 XML

```xml
<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <alias>小霄</alias>
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
    <media id="clip" src="media/imports/young.mp4" name="雨夜片段" />
    <media id="voice" src="media/imports/young.wav" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
```

ID、显示名称和转写规则见[对象标识与显示名](#对象标识与显示名)。ID 冲突时双方都不可解析，并提供为后来的对象分配新 ID 的修复。

- 根的 `id`、`kind`、`name` 必填。`kind` 取 `character|location|prop|style|voice|other`。先是零个或多个 `alias`，再是可选的纯文本 `summary`，然后恰有一个 `id="default"` 的基础变体，可以追加备选变体。
- 变体有 `id`、`name`，可含 `alias`，随后是恰好一个可以为空的 `desc`，以及任意个带 `id`、`src` 的 `media`。媒体元素可带 `name` 属性和 `alias` 子元素。创建实体时同步创建基础变体。应用规范输出将其排在首位，解析按 ID 确定身份。旧根属性 `default-variant` 按未知属性处理（`xml.unknown_attribute`）。缺少基础变体时报 `entity.default_variant_missing`，定位到根上的变体插入处；重复时报 `entity.default_variant_duplicate`，定位到后一处 `id`，附第一处位置。第一个媒体是主媒体；需要音频时取所选变体的第一条音频。媒体类型先按扩展名预判，使用前再用媒体事实核实。`src` 限于 `media/imports/` 或 `media/outputs/`。

### 生成 XML

```xml
<video-gen id="shot02" name="转身">
  <alias>Turn</alias>
  <params duration="5" model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="shot01#first" />
  </inputs>
  <prompt>延续 @{script/s02}，@{linxiao/elder} 缓缓转身。</prompt>
  <markers>
    <marker id="turn-end" name="转身定格" t="3.8s" />
  </markers>
</video-gen>
```

| 字段 | 约束 |
|---|---|
| 根 | `text-gen`、`image-gen`、`video-gen` 或 `audio-gen`，必填 `id`、`name`，可选根级 `alias` 子元素，写在 `params` 前。可选 `locked`，默认 false；锁定后级联跳过该节点，采纳新结果前须先解锁。 |
| `params` | 必填。`provider`、`model` 要么同时写在节点上，要么都继承清单同类型的模型对。属性名一律小写连字符；创作字段 `aspect-ratio`、`resolution`、`fps` 和 `language` 可分别覆盖清单 `creative_defaults` 中的同名键（决策 29）。音频节点必填 `mode`，取 `tts`、`music` 或 `sfx`。文本节点可用布尔值 `vision`、`doc-glossary`，默认 false。其余属性由所选模型和模式的参数 schema 声明类型、范围、单位、枚举、默认值、是否必填和组合条件。模型没有 schema、出现未知键或非法组合，都会阻止生成；只有通过 schema 验证的值才传给 provider。 |
| `inputs` | 可选。有序的 `ref` 列表，每项需要 `role` 和 `target`，`target` 是不带 `@{…}` 的地址。这里只放结构化输入。 |
| `prompt` | 必填，纯文本，可含引用。允许暂时为空，运行时按模型要求诊断。 |
| `markers` | 仅音视频节点。每个 `marker` 需要 `id`、`name`，可含 `alias` 子元素，时间字段取 `t`，或取非空的半开区间 `start`、`end`；取值使用 DSL 的时间字面量。视频的时间点用于选帧，音频的时间点只用于导航；区间选取同类型的片段。 |

拒绝 DTD、命名空间、自定义处理指令、未知元素和属性、重复的单值元素以及文本中的嵌套标记。允许标准实体、数字字符引用和注释。XML 诊断报告原文件的 UTF-8 字节区间。应用新建文件时使用 2 空格缩进、LF 换行、末尾一个换行、固定的元素和属性顺序，参数按字典序，有意义的列表保持原顺序。之后应用的结构化修改只替换最小的字段，并只规范化这个片段。Agent 或外部编辑写入的字节保持原样，避免行号和 Git 差异因无关的格式变化而失效。

### Markdown

```markdown
---
id: script
kind: script
name: 客栈
summary: 第一集
aliases: ["The Inn"]
section_aliases:
  s02: ["Turn"]
---

## 客栈初遇 {#s01}

@{linxiao} 推开木门。

## 转身 {#s02}

@{linxiao/elder} 循声回头。
```

- front matter 是以 `---` 分隔的 YAML 映射，需要字符串 `id`、`kind`、`name`，可选字符串 `summary`、`aliases` 列表及 `section_aliases`。章节别名只能指向文档中存在的显式锚点。`kind` 取 `script|storyboard|lore|notes`。拒绝未知键、重复键、YAML 标签与锚点、YAML 别名引用和多文档。
- 标题末尾的 ` {#id}` 是显式章节锚点，之前的可见标题文字是章节名称。markdown-rs 不解析这种属性，由 `text` 从标题文本末尾识别。一个章节从它的标题开始，到下一个同级或更高级标题或文件末尾结束；嵌套章节可以各自寻址。没有锚点的标题不可引用。
- 扫描引用时跳过围栏代码、缩进代码、行内代码、HTML 和链接目的地。`text` 只返回原文件区间，语义校验由本 crate 完成。
- 文档或章节展开进提示词时，保留 Markdown 正文，去掉 front matter 和锚点后缀。
- 富文本模式把锚点后缀显示为标题末尾的只读小标签（按 [Z2](#参考-zed-的实现) 的 crease 方式），原样写回；front matter 沿用编辑器现有的不透明块处理。新标题默认没有锚点。大纲右键菜单和「引用了没有锚点的标题」诊断的快速修复都提供「设为可引用章节」，用标题拼音生成锚点。

### 产出记录

生成 XML 只存配方。每个节点当前采纳的结果单独存放在 Git 跟踪的 `results/` 中，最多一个文件：

```json
{
  "version": 2,
  "node": "shot02",
  "src": "media/outputs/shot02-7f3a.mp4"
}
```

- 媒体产出写 `results/<node-id>.json`，字段只有 `version`、`node`、`src`。`node` 必须等于文件名，并且存在同 ID 的生成节点。`src` 指向 `media/outputs/` 下的不可变文件。
- 文本产出写 `results/<node-id>.md`，内容就是 UTF-8 正文，不带 front matter，按字面使用，不扫描其中的引用。这样文本产出在 Git 历史里能逐行比较，也无需 JSON 转义。
- 同一节点同时存在两种文件，或两个记录指向同一个 `src`，诊断为 `project_model.output_owner_conflict` 并列出双方。要合法复用产出，应通过符号引用。
- `results/` 由应用管理：Agent 文件工具拒绝写入，并提示改用采纳操作；外部编辑和 Git 恢复后的内容同样要通过所有权校验。
- 输入摘要、take ID、候选和运行历史只写在 `.openflow/tasks/`，通过项目 ID、节点 ID 和产出内容的哈希关联。复制配方文件不会复制产出。重命名节点时一并改名产出记录和活动任务的归属，不移动物理 take 文件。
- 新克隆的仓库没有任务记录，采纳的结果显示为 `UnverifiedOutput`：可以作为既有产出读取，运行面板标为待验证，级联把未锁定的此类节点列入计划。不伪造历史摘要。

### 画布数据与投影

```json
{
  "openflowCanvas": true,
  "version": 2,
  "id": "main",
  "name": "主画布",
  "aliases": ["Main"],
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
          "activeVariant": "elder",
          "collapsed": false
        }
      }
    }
  ]
}
```

根标记、版本、画布 ID、名称和节点列表必填，可选 `aliases`。节点 ID 在画布内唯一，坐标为有限数。视口及缩放存入 `.openflow/state.json`，缩放取画布允许的范围，首次打开采用 `(0, 0, 1)`。节点可选 `size`、`parentNode`，子节点坐标相对其所在的组。缩进两空格，对象键顺序固定，保留节点列表顺序，不内联大段正文、二进制或生成配置。画布不保存连线。节点类型是封闭集合：

| 类型 | 数据 |
|---|---|
| `ref` | `target` 是任意有效符号地址。可选的 `view.activeVariant` 只对实体根卡片生效，`view.collapsed` 默认 false。只按 ID 解析，目标不存在时卡片显示地址。 |
| `media` | 项目相对路径 `src` 和可选标签，可以作为 `media:` 引用的来源。 |
| `note` | `text` 是画布上的 Markdown 注释，其中的文字不进入语义图。 |
| `group` | 可选名称和组样式。原 `canvasGroup` 的布局和编组行为迁移到这里。 |
| `trumanmap` | `src` 指向 `scenes/<scene-id>/scene.json`，可选 `name`。场景数据由 trumanmap 模块管理。 |

**投影连线。** 画布上显示的线全部由 `app` 根据语义快照算出，不写盘。按（依赖的根、消费的根、用途：结构输入或提示词）聚合，每组最多画一条线。同一符号挂载多次时，优先连到与引用地址精确匹配的那张卡，其次按画布节点 ID 顺序选端点；消费端必须是生成节点的根卡片；原始媒体按路径匹配。在视口裁剪之前完成映射，平移时线不会跳动。用户从任意一张卡都能查看完整的用途列表。整理布局时，`app` 把投影线传给 `canvas` 作为分层依据。

**拖线和删线。** 从一张卡拖到生成卡的输入把手，打开角色选择器，只列出合法角色；确认后在一个事务里写 `<inputs>`。如果单值角色已被占用，选择器明确提示「替换」。删除一条结构输入投影线，就删除对应的 `<ref>`；提示词投影线不能直接删除，点击时跳到提示词中的引用位置。在画布上按 Delete 只解除挂载，不删除语义文件。

**改名。** 重命名会按最新索引扫描所有画布（包括未打开的），改写受影响的目标地址和变体视图值。存在无法排除的损坏画布时，阻止改名并列出该文件。

**粘贴。** 同项目粘贴为已有符号创建新的挂载。跨项目只粘贴纯文本和媒体文件；`ref` 卡跨项目粘贴时提示「引用卡只能在来源项目内解析」并拒绝（决策 16）。场景、媒体和镜头分析的播放、分析和导出能力继续由各自的工具提供，分析结果可以存为媒体或语义文本。插件中的 provider 继续通过模型目录运行；画布节点类型不对插件开放。

### 参考 DSL 的语言规范

源码地址和快照标签的映射见[引用源码与界面呈现](#引用源码与界面呈现)。

#### 词法与语法

引用只由 ASCII 可打印字符组成，大小写敏感，不做大小写修复或 Unicode 折叠。非 ASCII 字符只能以百分号编码形式出现在媒体路径里。下面是唯一的规范文法，解析器和一致性测试都以它为准：

```ebnf
(* 词法 *)
lower      = "a" | … | "z" ;
digit      = "0" | … | "9" ;
hex        = digit | "A" | … | "F" | "a" | … | "f" ;
unreserved = lower | "A" | … | "Z" | digit | "-" | "_" | "." | "~" ;
id         = lower { lower | digit | "_" | "-" } ;     (* 1–64 字节 *)
uint       = digit { digit } ;                         (* 超出 u64 为错误 *)

(* 语法 *)
reference  = "@{" address "}" ;
address    = "media:" media_path [ "#" selector ]
           | id [ "/" id [ "/" id ] ] [ "#" selector ] ;
media_path = ( "imports" | "outputs" ) "/" segment { "/" segment } ;
segment    = pchar { pchar } ;
pchar      = unreserved | "%" hex hex ;
selector   = "name" | "summary" | "desc" | "image" | "output" | "first" | "last"
           | "t=" time | "f=" uint | "at=" ratio ;
time       = uint ( "ms" | "s" | "." frac3 "s" | ":" digit digit [ "." frac3 ] ) ;
frac3      = digit [ digit [ digit ] ] ;
ratio      = "0" [ "." frac4 ] | "1" [ "." zero4 ] ;
frac4      = digit [ digit [ digit [ digit ] ] ] ;
zero4      = "0" [ "0" [ "0" [ "0" ] ] ] ;
```

**LL(1)。** 词法器按最长匹配产生 token：`media:` 是保留 token，单独的 `media` 是合法 ID；选择器关键字整体读取，所以 `f=` 与 `first` 不冲突。每个选择点只看下一个 token：

| 位置 | 下一个 token | 分支 |
|---|---|---|
| `@{` 之后 | `media:` | 媒体路径 |
| | ID | 符号地址 |
| ID 之后 | `/` | 下一级成员，最多两级 |
| | `#` | 选择器 |
| | `}` | 结束 |
| `#` 之后 | 七个固定名之一，或 `t=`、`f=`、`at=` | 对应分支，选择器后不允许任何尾随内容 |
| 时间的 `uint` 之后 | `ms`、`s`、`.`、`:` | 四种时间写法 |
| 路径段之后 | `/`、`#`、`}` | 下一段、选择器、结束 |

各分支的 FIRST 集互不相交，因此文法无歧义，单遍读取、不回溯，每个字节只读一次。

**数值。** 时间一律归一为整数毫秒：`2.4s` 为 2400，`3800ms` 为 3800，`1:02.5` 为 62500。`m:ss` 形式的秒必须小于 60，不支持小时。小数超过 3 位是错误，不做舍入。帧号 `f=` 按显示顺序从 0 起计。比例 `at=` 归一为万分比整数：`0.125` 为 1250，`1` 为 10000；整数部分只能是一个 `0` 或 `1`，`1` 后的小数必须全为零，小数超过 4 位是错误。其他整数允许前导零，规范打印时去掉。数字按 `u64` 检查溢出。比例换算成实际显示时刻时用有界整数乘除并向下取整，`1` 直接取尾帧。

**媒体路径。** `media:imports/a.png` 指 `media/imports/a.png`。路径段只能直接包含 ASCII 字母、数字和 `-_.~`，其他字节（空格、`%`、中文、`#`、`}` 等）按 UTF-8 字节写成大写 `%HH`，例如字面 `}` 写 `%7D`，空格写 `%20`。每段只解码一次并验证 UTF-8；解码后拒绝路径分隔符、控制字符、空段、`.` 与 `..`、冒号和平台保留名。XML 的 `src` 和画布的媒体字段使用普通相对路径，不做百分号编码。

**字面 `@{`。** Markdown 中写 `\@{`，即 CommonMark 的反斜杠转义。XML 文本中同样写 `\@{`：紧挨在 `@{` 前的一个 `\` 是转义符，编译时删除；其他位置的反斜杠都是普通字符。也就是说，XML 里无法在引用前紧接一个字面反斜杠，需要时加一个空格。代码区间和围栏代码中的 `@{` 永远是字面文本。

**不会误识别。** 邮箱地址的 `@` 后面不会紧跟 `{`。Markdown 标题属性以 `{#` 开头，并且在扫描前就被剥离。扫描只在解析器给出的允许区间内进行，代码和 HTML 已被排除。XML 文本扫描的是原始字节而不是解码后的文本：合法引用只含 ASCII 且不含 `&`、`<`，所以引用区间与原文件一一对应；`&#64;{` 解码后虽然是 `@{`，但不会被当作引用，这也是 XML 里写字面 `@{` 的第二种方式。引用内的 `&` 会结束当前引用，并报 `ref.unexpected_token`。

**版本。** 引用文法随清单的 `schema_version` 演进，引用本身不带版本标记。

#### 语义规则

AST 只验证词法、数值形状和路径段。语义按以下顺序解析：根 ID（或媒体路径）、根所属的唯一类别、逐级成员、选择器与目标类型、产出和时间事实，最后是消费者的能力。

| 根类型 | 可用成员 | 可用选择器 |
|---|---|---|
| 实体 | `变体` 或 `变体/媒体`，最多两级 | 根和变体：`name`、`desc`、`image`，根另有 `summary`。裸根和裸 `/default` 取同一基础变体，根上的 `desc`、`image` 也取该变体。媒体成员：`name`（未命名时为媒体 ID）；图像和视频支持 `image`，视频另支持 `first`、`last`、`t=`、`f=`、`at=`。 |
| 文档 | 一级章节锚点 | `name`，根另有 `summary`。 |
| 生成节点 | 一级时间标记 | `name`、`output`；图像和视频节点另有 `image`，视频节点另支持抽帧选择器。时间标记的裸引用取该点或区间，`#name` 取标记的 `name`。 |
| 媒体路径 | 无 | 图像和视频支持 `image`，视频另支持抽帧选择器。 |

`#image` 取所选主媒体的图像，视频取首个显示帧，缺失时诊断。帧号和时间按显示顺序定位，取覆盖该时刻的显示帧，时长的终点不包含在内。越界时报告源位置。在不知道媒体实际时长前，语义层返回媒体事实需求，而不是猜测。语法正确的 `script/s01#image` 是选择器与类别不匹配的语义错误。

所有诊断码都在 `project_model.` 命名空间下，DSL 专用码以 `ref.` 开头：

| 诊断码 | 精确区间 |
|---|---|
| `ref.unclosed`、`ref.too_long` | 从 `@{` 到换行、下一个 `@{` 或 1,024 字节上限。 |
| `ref.invalid_id`、`ref.unexpected_token` | 非法 ID 或当前 token；缺少 token 时为零宽位置。 |
| `ref.invalid_path_escape`、`ref.invalid_path` | 非法编码，或解码后不合法的路径段。 |
| `ref.unknown_selector`、`ref.invalid_argument`、`ref.numeric_overflow` | 选择器名或参数。 |
| `ref.root_missing`、`ref.root_ambiguous`、`ref.member_missing` | 出错的根或成员；歧义时附带候选文件。 |
| `ref.selector_forbidden`、`ref.media_missing`、`ref.selector_out_of_bounds` | 选择器或媒体地址，附被引用的文件和合法范围。 |
| `ref.context_forbidden`、`ref.slot_unavailable` | 当前用途或槽位目标，附角色和能力原因。 |

**首尾显示帧。** `#first` 与 `#last` 适用于视频生成节点的采纳产出（`@{shot01#first}`、`@{shot01#last}`）、实体变体选定的视频媒体（`@{linxiao/default/clip#last}`）和原始视频路径（`@{media:imports/a.mp4#first}`）。相同地址可直接写入 `<inputs>` 的 `target`，省略外层 `@{…}`。解析后的值是同一类帧选择请求。

首、尾取可播放时间线中实际呈现的第一、最后一个视频帧。按呈现顺序及容器 edit list 映射后的时间线定位，覆盖 VFR 与非零起点。解码预滚、剪掉的样本和结束后缓冲不参与；尾部的黑帧、重复帧若实际显示则参与。用实际时间表定位，避免用标称帧率或时长减一个常数推算。没有可显示帧时报媒体诊断，无法精确执行时报能力诊断。

视频帧选择器的补全首先列出 `#first`、`#last`，其次列出其他帧选择器。Chip 用来源标签加「首帧」或「尾帧」，例如 `@{shot02#last}` 显示「转身 · 尾帧」；hover 保留完整地址，复制保留原始源码。

#### AST、错误恢复和改名

采用小型、带类型、无损的 AST，不使用 rowan 或 tree-sitter（Zed 的语言层依赖 tree-sitter，但本 DSL 是单行的 LL(1) 文法，不需要增量语法树）：补全要知道光标在哪一段，hover 按段工作，改名只能改写 ID 段的字节，这些需求一个小 AST 足够。AST 借用原始字节，记录整体区间，根、每个路径段、每个成员和选择器各自的区间，规范数值，以及最多一个首要语法错误。

- **恢复。** 扫描遇到 `}` 时完成一个引用；遇到换行、下一个未转义的 `@{` 或 1,024 字节上限时结束当前引用，并从该边界继续扫描，所以扫描不会失控。上限位置对齐 UTF-8 边界。解析失败时保留已读出的段和期望的 token，供光标处补全、逐段 hover 和诊断使用。任何畸形输入都产生带精确区间的诊断，绝不 panic。
- **打印。** 语法层规范打印保留语义值与成员；语义层已确认实体身份后，把无选择器的 `@{linxiao/default}` 规范输出为 `@{linxiao}`。带选择器或媒体子成员时保留 `/default`，避免混淆根与变体字段。语义往返比较解析后的引用；原文打印保留原始字节和拼写。
- **改名。** 根据 AST 只替换根 ID 或成员 ID 的原始区间，并在写入前核对这些字节仍是预期值。因为合法引用在 XML 和 Markdown 中都是原样的 ASCII 字节，不需要转义映射。

#### 性能与偏移

先用 `memchr` 查找 `@`，再检查后一个字节是否为 `{`，整体 O(n)，不用正则，不回溯。文本变更时只重新扫描对应的字段或文件，不做增量解析；受影响的投影按反向依赖传播。存储和改写一律使用 UTF-8 半开字节区间。每个文件预先计算行起点，换算字符列或 UTF-16 列时只扫描命中行。GPUI 编辑器按自己的偏移协议转换，并保持 IME 组合状态。扫描器以迭代器流式产出结果，达到每个源文件的上限后汇总诊断，不再分配。预算见[验收与测试](#验收与测试)。

#### 语言服务与语言服务器

现在只实现进程内语言服务：补全、hover、诊断、跳转定义、查找引用、改名和 code action，全部作用于不可变快照，接口形状参照 LSP（[Z5](#参考-zed-的实现)）。诊断按 [Z4](#参考-zed-的实现) 的方式分组存放。核心是纯函数，所以不需要单独进程。

- 增量计算：Salsa 能自动跟踪细粒度查询的读集合，代价是额外的缓存、生命周期和并发调试复杂度。本设计用显式的文件级和成员级失效索引；只有预算达不到、且 profiling 显示存在重复派生时，才重新评估。
- 以后的 `openflow-lsp`：项目是 Git 仓库，用户和 Agent 也可能在 Zed、VS Code 中打开。可以在同一核心上做一个薄的 stdio 适配器，需要补齐：编辑器未保存内容的 overlay、客户端版本号、workspace 文件变化流、握手时协商 UTF-8 或 UTF-16（缺省 UTF-16）、取消，以及多文件改名的 workspace edit。本阶段不实现。

#### 一致性测试

[实体夹具](../fixtures/project-references/entity.xml)和[一致性用例](../fixtures/project-references/cases.toml)覆盖基础变体、裸引用别名、各类首尾帧来源、输入角色及显示顺序。合法和非法示例统一存在一个数据文件中，每条带规范 AST 或稳定诊断及字节区间。解析器测试加载它；本文的示例表和 Agent 速查表也由它生成，并检查是否漂移。另对 Unicode、转义、前缀、截断、超长和反复改写做 `proptest`，并提供 `cargo-fuzz` 入口，覆盖不可信文本和转义往返。 [命名夹具](../fixtures/project-references/identity.toml)另核对 ID 转写、别名搜索、重名提示及剪贴板投影；[章节别名](../fixtures/project-references/script.md)和[画布名称](../fixtures/project-references/main.json)分别覆盖文档与画布。

| 输入 | 规范值或诊断 |
|---|---|
| `@{linxiao}` 与 `@{linxiao/default}` | 均解析到基础变体；语义规范输出用裸根。 |
| `@{shot01#first}`、`@{shot01#last}` | 视频产出的首、尾显示帧。 |
| `@{linxiao/default/clip#last}` | 实体视频媒体的尾显示帧。 |
| `@{media:imports/a.mp4#first}` | 原始视频的首显示帧。 |
| `<ref role="last-frame" target="media:imports/a.mp4#first" />` | 明确把首显示帧绑定到尾帧槽。 |
| `@{shot01#t=1:02.5}` | `TimeMs(62500)`，规范打印为 `@{shot01#t=62500ms}`。 |
| `@{shot01#at=0.125}` | `RatioBasisPoints(1250)`。 |
| `@{media:imports/A%20B%7D.png}` | 路径 `media/imports/A B}.png`。 |
| `@{x#at=1.01}` | `ref.invalid_argument`，区间 `[7,11)`。 |
| `@{x#foo}` | `ref.unknown_selector`，区间 `[4,7)`。 |
| `@{x/young` 后接换行 | `ref.unclosed`，区间 `[0,9)`，保留根和已读出的成员。 |
| `@{script/s01#image}`，`s01` 是文档章节 | 语法合法；语义 `ref.selector_forbidden`，区间 `[13,18)`。 |

### 引用源码与界面呈现

引用源码、聊天记录和结构化输入存 ID 地址。界面通过当前项目的语义快照解析同一地址并生成显示路径。编辑名称只写对象自身的 `name`；快照更新时立刻重绘所有相关 Chip，引用所在文件及其撤销历史保持原样。改 ID 走 `semantic_rename` 的项目事务。Agent 读写原始 ID，调用 `semantic_query` 按名称或别名查到候选 ID 再引用。

#### 显示路径

Chip 用「 · 」连接名称路径与选择器标签。名称来自已解析对象，原始媒体来自快照中的媒体条目名称，未命名时用解码后的文件名作为回退。对象名称、标题及别名都是用户内容。下列应用词汇和带数值的标签模板经 `t!` 本地化。

| 源码形式 | 呈现 |
|---|---|
| 裸实体、裸 `/default` | 实体名称，如「林霄」。二者是同一基础目标。 |
| 实体变体、变体媒体 | 「林霄 · 老年」或「林霄 · 少年 · 雨夜片段」。显式写出 `/default` 的成员路径或选择器时，显示基础变体名。 |
| 文档、文档章节 | 「客栈」或「客栈 · 转身」，章节使用去掉锚点的标题文本。 |
| 生成节点、时间标记 | 「转身」或「转身 · 转身定格」。 |
| 原始媒体 | 媒体显示名或文件名，如「雨夜片段.mp4」。 |
| `#name`、`#summary`、`#desc`、`#image`、`#output` | 在对象路径后附「名称」「摘要」「描述」「图」「产出」。 |
| `#first`、`#last` | 附「首帧」「尾帧」。 |
| `#t=2.4s`、`#f=0`、`#at=0.125` | 附「2.4s 处的帧」「第 1 帧」「12.5% 处的帧」，Tooltip 保留从零起算的原始帧号和精确地址。 |

有效引用显示名称路径，媒体事实待确认时保留名称并显示可访问的等待状态。无法解析或选择器无效时，用错误样式保留原始 ID 地址并提供「重新链接」及可用修复。内联代码、围栏代码及 DSL 排除的区间保持原始文本。有效和待确认的 Chip 宽度受行内容区约束，名称太长时保留末级名称和选择器、压缩中间层并按字素簇截断。Tooltip 及键盘打开的详情同时显示完整名称路径、原始 ID／选择器地址和状态；失效项有可确定的名称时在详情中补充。屏幕阅读器读「实体 林霄，变体 少年」及选择器或等待状态，失效时说明引用无效并朗读原始地址。

#### 编辑、剪贴板与查找

- Chip 是覆盖源码范围的原子行内装饰。光标左右移动整体跳过；选区部分落入 Chip 时扩展到完整源码范围。光标在右侧按 Backspace、左侧按 Delete 或选中 Chip 后按删除键，第一次就删除整个 Chip，为一步撤销。
- 单击 Chip 或选中 Chip 后按 Enter，在锚定的轻量选择器中修改变体、媒体和选择器。Cmd/Ctrl+点击跳到定义，键盘可从详情执行同一跳转动作。Escape 关闭，焦点和光标回到引用；选项确认后用一个源码补丁替换整个范围。
- 在允许引用的文本区输入 `@` 打开补全。索引按名称、拼音、首字母、别名和 ID 匹配，行内主显示名称，ID 作次级文本。选择即写入规范 `@{…}`，光标落在 Chip 之后并产生一步撤销。拖入同项目库卡片走相同插入事务。
- IME 组合限定在相邻文本范围，候选窗以组词光标的实际位置显示；组合期间不重算 Chip 的选择边界，不触发 `@` 补全。提交后再按受影响的源码范围更新装饰。
- 每个编辑器提供「显示源码」动作，焦点在编辑器内时用 Cmd/Ctrl+Alt+I 切换。源码模式显示同一缓冲区的可编辑 `@{…}`；切换本身不写盘、不进撤销栈，保留源码光标位置。返回名称模式重解析，恢复有效引用及待确认、失效状态；落在引用内部的光标贴到最近边界。
- 复制时写入携带源码和来源项目 ID 的私有剪贴板格式 `application/x-openflow-reference-fragment+json`。名称模式的默认公开 `text/plain` 使用显示名称，便于粘贴到其他应用；源码模式或「复制源码」明确提供原始 `@{…}`。同项目 Openflow 粘贴优先使用私有源码。跨项目私有引用遵循决策 16；外部普通文本中的 `@{…}` 按当前项目解析，有效引用重新生成 Chip，失效引用可重新链接。
- 查找默认匹配显示文本，可选择「查找源码」匹配 ID、原始选择器及其他文本。结果命中引用时整枚 Chip 高亮。普通单个或全部替换跳过与引用源码相交的项，显示跳过计数；使用 Chip 选择器改引用，或在源码模式手动直接编辑。代码区的字面文本仍按普通编辑规则。

#### 呈现表面与实现边界

| 表面 | 呈现与操作 |
|---|---|
| Inspector 和节点卡片提示词编辑器 | 同一原子装饰和引用选择器，支持源码切换。 |
| Markdown 富文本编辑器 | 用解析器提供的非代码区间绘制 Chip，保留原编码、源码和锚点。 |
| AI 聊天输入 | 保留编辑缓冲区的 ID 文本，支持库拖入和同项目粘贴。 |
| AI 聊天记录 | 用户和 Agent 消息按同一快照呈现引用。模型写出的不存在的 ID 呈现失效状态，可看诊断和在可编辑草稿中重新链接；历史消息保持原文。 |
| 画布卡片预览 | 共用只读显示路径；聚焦或悬浮查看完整对象和地址。 |
| 诊断与 hover | 诊断主文用已知名称，次级文字列 ID；未知对象列原始地址。hover 展示完整名称路径、源码地址、类型、状态与定义入口。 |
| 编译提示预览 | 精确显示编译器实际展开的文本和绑定槽，名称遵守编译策略。 |
| 版本历史 diff | 原始文本及 ID；可选注释显示相应提交快照下的名称，原始差异不改写。 |
| 候选、take 和任务历史 | 对可解析对象显示当前名称。历史执行详情保留当时的名称提示和实际编译文本，提供 ID 作为次级可复制字段。 |

内建 `rich-text` 和提示词输入共用作用于 UTF-8 源码区间的原子装饰契约。宿主传入当前缓冲修订、互不重叠的区间以及从快照派生的标签、交互或只读状态和无障碍信息。编辑器持有源码、选区、IME 与撤销；装饰保存用于显示的投影，并把选择、删除和命中测试映回源码位置。修改请求附预期文本和修订，拒绝过期装饰上的编辑。参考 [Zed 的 crease、fold 和 inlay](#参考-zed-的实现) 的设计，按 GPL 规则自行实现。当前快照更新后按依赖只重绘有关的可见引用；按键只重扫受影响的块，禁止在 render 中同步扫描文件、拉取媒体或编译。以既有输入回显 p95 ≤16.7 ms 和补全 p95 ≤2 ms 作为预算，在 5k 符号夹具中加入长提示词和连续 Chip，验收每键成本。

### 按上下文编译

**继承与模型校验。** 新节点省略未覆盖的创作键。编译先确定节点的 provider/model 对，再逐字段求值：节点显式值 → `creative_defaults`。图片和视频使用比例与分辨率，视频使用帧率；每个节点均可覆盖这四项；对输出类型不适用的数值保留为创作上下文，无需交给 provider。缺少模型对时要求用户选择。适用的值由 adapter 映射到该模型 schema 的参数或约束，再校验联合组合。若模型以宽高而非档位接收分辨率，按比例换算后验证尺寸及对齐要求，无法按模型规格表达时给出诊断。模型不能表达或不接受的适用默认值产生 `generation.invalid_creative_default`，定位到清单键并说明受影响节点；显式覆盖错误定位节点参数。请求和报价都停在该诊断，应用不舍弃字段也不改用模型默认值。修复时可以在节点覆盖该字段或修改项目默认值。

**内容语言。** 编译的中立计划保留解析后的 `language`。adapter 有语言字段时按 schema 校验并填写，否则在编译提示中加入对应的内容语言要求，保留用户原始提示词和引用展开。若模型声明支持的语言范围，继承或覆盖的语言都须通过该校验。预览、报价和实际请求基于同一计划。有效模型和实际使用的继承字段参与配方指纹。修改项目名称、项目封面或被相关节点覆盖的默认值不会使节点过时。

先解析和验证引用。验证失败时原文保留在编辑器中供诊断，生成被阻止；纯展示的场合不会为了校验动态位置而启动媒体探测。

下表每格写作「文本 / 槽位 / 回退」，`—` 表示无，字母含义见表后。

| 目标及形式 | 生图 | 生视频 | 音频（TTS／配乐／音效） | 文本生成 | 结构输入 | 文档展开中的提及 | 实体描述 | 聊天回合 | 编辑器 Chip／悬浮／画布／补全 |
|---|---|---|---|---|---|---|---|---|---|
| 人物根（基础变体）或显式变体 | D/I/i | D/I/i | N/Aᵛ/i | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 地点根（基础变体）或显式变体 | D/I/i | D/I/i | D/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 道具及其他根或变体 | D/I/i | D/I/i | N/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 风格根或变体 | S/Iˢ/i | S/Iˢ/i | S/—/— | S/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| 音色根或变体 | D/—/— | D/Aᵃ/i | D/Aᵛ+P/i | D/—/— | R | N/—/— | N/—/— | C/—/— | U |
| 显式 `#name`、`#desc`、`#summary` | F | F | F | F | R | N/—/— | E¹ | C/—/— | U |
| 文档根或章节的裸引用 | B/—/— | B/—/— | B/—/— | B/—/— | R | N/—/— | E | C/—/— | U |
| 文本节点裸引用或 `#output` | O/—/e | O/—/e | O/—/e | O/—/e | R | N/—/— | E | C/—/— | U |
| 图像节点裸引用 | N/I/i | N/I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| 视频节点裸引用 | N/I/i | N/Vᵣ→I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| 音频节点裸引用 | N/—/— | N/Aˡ/i | N/Aᵃ/i | N/—/— | R | N/—/— | E | C/—/— | U |
| 图像、视频、音频节点的 `#output`，媒体成员，媒体路径，时间标记，`#image` 或抽帧 | X | X | X | X | R | N/—/— | E | C/V/i | U |

文本：

- **N** 对象的 `name`，名称缺省的媒体绑定以 ID 回退。别名与转写只用于查找，不进入编译结果，也不影响其指纹。裸实体或裸 `/default` 共用实体显示名；显式备选变体带面包屑，如「林霄·老年」。
- **D** 「N（描述）」，描述为空时就是 N。地点在音频提示词中的描述用作环境氛围。
- **S** 同 D；落到普通图像槽或纯文本时，描述前加 `style: `。
- **F** 字段的精确内容。可选的摘要缺失时为空，并给出提示。
- **O** 当前采纳的文本产出。只用名字的场合不要求已有产出。
- **B** 展开文档或章节正文，其中的所有引用一律按 N 展开，不递归展开内容，也不绑定媒体。这样剧本里的台词不会因为提到某个人物就自动插入外观描述或占用参考图槽位；只有节点自己显式写的引用才绑定媒体。`text-gen` 可以设置 `doc-glossary=true`，在提示词末尾附一次去重的术语表：按正文中首次出现的顺序，列出被提到的实体变体及其描述，仍不绑定媒体。
- **C** 每个聊天回合按规范地址去重，注入一张紧凑数据卡：ID、名称、类别，以及受长度限制的描述、章节摘录或产出摘要。发送时冻结卡片内容，卡片作为数据而非指令提供给模型。
- **U** 只用于展示：名称、地址和只读预览描述符；Chip 保留原引用文本，目标缺失时显示地址。
- **X** 用中立的槽位记号替换引用文本，例如 provider 渲染为「图 1」。媒体成员和 `#output` 绑定其原始类型；抽帧得到图像，区间得到同类型片段，音频时间点无法绑定。
- **R** 不产生提示词文本，绑定到所选角色，角色表见下。
- **E** 实体描述中不允许的目标。**E¹** 实体描述中只允许实体和变体的 `#name`。实体描述里的裸引用只取对方的静态名称，不展开对方的描述，所以互相引用不会形成环。

槽位：

- **I** 绑定参考图；目标的主媒体或产出是视频时取首个显示帧。**Iᵛ** 只在模型支持视觉且节点设置了 `vision=true` 时绑定。显式的图像引用（`#image`、媒体成员、抽帧）在支持视觉的模型上不受 `vision` 开关限制。**Iˢ** 优先使用专用风格参考槽，模型不支持时退回普通图像参考，并保留 `style: ` 描述。
- **Vᵣ→I** 依次尝试参考视频、首帧参考图、纯文本。
- **Aᵛ** 在当前 TTS、配乐或音效模式下，把变体的第一条音频绑定为音色参考。人物在音频中不带外观描述。**P** 同时设置参数 schema 中声明的引用型 voice 参数；绝不把实体 ID 当作模型的音色 ID。节点上显式写了 voice 参数时，以显式值为准并给出警告。
- **Aᵃ** 普通音频参考；**Aˡ** 口型同步音频。都需要模型接受对应的输入角色。
- **V** 只对视觉模型随卡片附主图或视频静帧，计入同一会话的附件预算。聊天中显式引用的媒体不可用时，保留卡片并给出诊断。

回退：

- **i** 绑定失败时只保留该格的文本。变体缺媒体或缺可选样本给信息提示（`no_variant_media`）；容量不足、能力不支持或来源不可用给警告（`implicit_slot_dropped`）。
- **e** 需要的产出缺失，报错（`missing_output`）。
- 显式槽位（`<inputs>` 和显式媒体引用）必须绑定成功，否则在提交前报错，绝不等到 provider 才失败。

| 角色 | 输入值 |
|---|---|
| `first-frame`、`last-frame`、`reference-image`、`style-reference` | 图像或视频帧。显式 `#first` 或 `#last` 先解析帧，再绑定到所选槽。只有裸视频绑定到首帧、尾帧角色时，才按角色自动取首、尾显示帧。 |
| `inpaint-mask`、`control-depth`、`control-pose` | 图像原件。 |
| `reference-video` | 视频或视频区间。 |
| `voice-reference`、`audio-reference`、`background-audio`、`lip-sync-audio` | 音频或音频区间；裸实体取所选变体的音频样本。 |
| `system-context` | B、O 或显式 F。 |
| `attachment` | 参数 schema 声明的媒体类型。 |

**聚合。** 纯函数 `reference_effect` 实现上表：输入解析后的目标、引用形式、消费上下文和模型能力，输出文本片段、候选槽位、参数效果和诊断。聚合器先按结构输入的顺序和显式引用的出现顺序预留强制槽，再按「专用音色或口型、风格、人物、地点、其他」的优先级分配隐式槽，同级按出现顺序。容量不够时低优先级先回退为纯文本，并给出警告。

**去重。** 重复的裸引用，以及与基础变体等价的引用，归为同一目标：第一次出现时展开完整文本，之后只输出名字并复用已绑定的槽。已经展开过的文档正文或章节再次出现时只输出名字。不同的引用形式分别编译；只有角色、媒体身份和变换都相同的槽才合并。单值角色收到两个不同的结构输入是错误。

**编号与限制。** 槽位最终编号先排结构输入，再按提示词中的首次出现顺序。模型能力变化时按同一规则确定性地重新编译。运行前验证模型专有的组合、MIME、长度和容量；核心上限为 100,000 字符、256 个槽和 4,096 次引用。字面文本与槽位片段分开存放，所以文本中的花括号不会被 provider 当成占位符。

**与 provider 的衔接。** 视频请求复用 `providers::ReferenceSlot`（现有 `Media`、`FirstFrame`、`LastFrame`、`Text`）和 `VideoRequest::reference_order`；其他请求类型和新角色补充带角色的槽位和有序传输，由各 provider 渲染自己的引用语法和附件格式。「预览编译结果」直接展示同一个中立计划：文本、槽序、有效参数和诊断；能渲染文本的 adapter 再用同一个纯渲染函数显示实际提示词。

### 媒体事实与新鲜度

1. **一次解析，三种索引。** 每个文件修订只解析一次，产出三种索引：语法上的用途索引；按字段和成员定位的求值依赖；实际消费生成产出的执行 DAG。名字叶子、文档展开中的名字和不透明的产出不再递归。用强连通分量发现自环和执行环，报告相关位置，阻止经过该分量的运行计划。
2. **纯编译，事实外取。** 编译返回 `Pending`（附去重后的事实请求：类型、长度、尺寸、时长、源摘要，必要时还有 VFR 时间表），或 `Invalid`，或 `Ready`。`app` 在后台以有限并发异步收集事实，只回填给项目 epoch、目录版本和源修订都匹配的请求。诊断先显示静态结果。短暂的媒体错误可以重试；能力缺失在提交前报告。
3. **媒体后端。** 现有 `media::PlaybackBackend::extract` 是排队请求，以 `PlaybackEvent::Extracted` 完成。在此基础上补充时间表、按显示帧选帧和音视频区间操作。macOS 用 AVFoundation，Linux 复用现有播放后端；Windows 当前的 `playback/windows.rs` 只返回 `BackendUnavailable`，先通过现有 FFmpeg 工具通道提供语义提取。无法满足精确语义时报告不可用。只有预览和实际运行才物化帧或片段，查询事实不解码帧。FFmpeg、AVFoundation 和哈希都在后台工作线程上执行，执行期间不持有语义锁或项目写锁。
4. **输入指纹。** 用带版本的域分隔和长度前缀，把有效参数、模型和 adapter 的语义版本、最终文本片段、槽序和所选媒体的身份合成摘要。媒体身份是源文件的 BLAKE3 哈希、归一化的选择器和变换版本。指纹不包含抽出帧的哈希、临时路径、take ID、快照版本和格式空白。时间标记按解析后的点或区间参与，改标记名称不影响媒体值。
5. **Merkle 组合。** 字段、变体、章节和产出各有叶子指纹和复合指纹；基础变体的字段和主媒体选择也是依赖。反向索引只让实际读取的投影失效，所以只改摘要或无关变体不会向下传播。节点的陈旧原因分两种：自身配方与上次运行的摘要不一致；上游待更新。上游锁定会阻断其配方陈旧的传播，但如果锁定节点的产出字节或时间标记被直接修改，下游仍然失效。单节点运行允许明确使用已保存但过时的上游产出；级联会先运行必要的上游。状态为 `MissingOutput`、`PendingFacts`、`Invalid`、`UnverifiedOutput`、`Fresh`、`Stale` 之一，另带锁定和任务状态。未核实的产出不能标为 `Fresh`。
6. **源哈希缓存。** `.openflow/cache/` 按规范路径、大小和纳秒 mtime 保存源文件摘要，并记录可用的文件身份。缓存未命中时才流式读取，读前读后各核对一次元数据。媒体 watcher 事件让对应条目失效，即使元数据相同；监视中断过或时间精度不可靠时，相关条目在下次使用前重新核对。应用管理的媒体路径不可变（替换总是产生新路径），因此常规路径下缓存足够可靠。付费提交前，对自上次监视中断以来未重新核对过的输入重新计算哈希；与计划不符时重新编译，不提交。帧和片段缓存的键包含源摘要、选择器、物化版本和尺寸，尺寸只影响展示缓存。正常的陈旧计算不抽帧，也不重读媒体。

### 面向 LLM 编辑的格式设计

项目中几乎所有文本文件都由 LLM 编写和修改。本节的结论约束了前面各节的格式选择。

#### 候选格式比较

| 候选 | 转义陷阱 | 编辑局部性与诊断精度 |
|---|---|---|
| XML | 正文中裸 `&`、`<` 必须转义，属性还要处理引号；标签必须配对。 | 元素有名字、彼此独立，便于按块精确替换；属性、文本和引用都有字节区间，裸符号错误能给出小范围修复。 |
| Markdown + YAML | 正文不用转义；元数据中的冒号、井号、缩进、布尔值和列表写法容易改变结构。 | 提示词正文最好写；但变体和结构输入需要嵌套，多种等价写法会降低字符串替换的命中率。 |
| TOML | 多行字面字符串适合大多数提示词，但三引号和数值、日期、布尔的解释仍需约束。 | 列表和表头便于定位；重开表、交错的数组表、重复键会造成跨段错误。解析器能给出源区间。 |

**评测。** 实体和生成节点使用 XML。以下是签字采用的可复现评测设计，执行记录和限制见[评测结果](../evals/project-model/results.md)。

- 固定 24 个典型编辑任务：新建、提示词含 `&` 或 `<`、按 ID 替换描述、增删一条媒体、切换默认变体（现行格式固定基础变体，该题只为保持冻结样本可比）、换模型和参数、跨文档引用、复制节点等；另有 4 个阅读题，直接核对答案。
- 每种格式使用同一份语义夹具、相同的上下文和工具，从干净文件开始，每题每种格式设计为三轮。三种速查表使用相同模板，每份不超过 320 token。负责人指定只用 OpenCode 的 Vibe DeepSeek（`vibe-agent/deepseek-v4-1-flash-1017`）和默认采样，以弱模型在通用编码工具里的读写表现检验格式门槛。固定 OpenCode 版本、模型、题目和评分脚本。
- 记录首次写入的解析失败、首次写入的语义错误、看过一次诊断后的失败、补丁范围和输出 token 数，并核对阅读题准确率。语义正确与否用 AST 比较，不按字节比较。
- 决策规则：按首次写入语义错误率、解析失败率、一次修复后的成功率依次排序。把 XML 与第一名的首次失败率之差乘以 24 折算成题数，不超过 2 题时保留 XML，因为解析和诊断实现已经存在；否则采用第一名。
- 签字依据：负责人以完整的第一轮（84 次）签字并停止其余轮次。三种格式首轮全部满分，题目区分度不足，结果只说明三种格式都达到弱模型门槛，XML 是并列时按规则保留的基线；补丁更小和输出 token 更少只是次要证据。更难的跨文件编辑由 3D 的 Agent 回归用例持续覆盖。

**XML 中的裸 `&` 和 `<`。** 当词法错误可以确定落在 `prompt` 或 `desc` 的文本中，且只把该字符换成 `&amp;` 或 `&lt;` 后整个文件就能通过解析时，诊断附带这个精确修复。无法判断是标记还是正文时，只给位置和改写示例。应用不自动修复：修复由 Agent 的下一次编辑或用户明确点击应用。选择诊断加修复而不是宽松解析，是因为宽松解析会让同一份文件在应用和 Git、编辑器里有两种含义。

#### 机器字段不进编辑文本

输入摘要、take ID、候选、checkpoint 和配方历史只存在 `.openflow/tasks/`；Git 跟踪的只有[产出记录](#产出记录)中的最小采纳指针或文本。LLM 不会看到也不会复制这些值。复制节点文件不会复制产出；两个记录指向同一产出时报 `output_owner_conflict`。

#### 不静默改动 Agent 写入的字节

应用从不重写 Agent 刚写入的文件：不规范化格式，不自动修复，不重排属性。应用自己的结构化修改只替换相应片段，格式确定且稳定，所以 Agent 之后读到的内容与它写的一致，后续的字符串替换不会因格式漂移而失败。

#### 写入、校验、修复的循环

- Agent 的写入总会发布，除非修订冲突、写了受保护路径（`.git/`、`.agent/`、`.openflow/`、`results/`）或修改了清单的应用专用字段。多文件改动在中途必然暂时不一致，所以不因诊断拒绝写入。整文件写入按 Agent 读取时的修订计算出文本区间补丁，在最新修订上重放；只有与之后的改动重叠时才算修订冲突。
- 写入后，用刚发布的内容和最新快照同步完成语法、重复 ID、未知参数和断链诊断，结果放在同一次工具返回里：已写修订，以及 `file:line:column [code] message`，能给出时附上具体的替换建议，例如「是否想写 `@{linxiao/default}`？」。先列本次写入触及的错误，最多 20 条，附省略数量和继续查询的方式。依赖媒体事实的诊断可以先标 `pending`，之后查询。
- 修订冲突时返回当前修订、当前内容（超过工具限额时给出可读取的分片范围）以及冲突的字段，Agent 不会拿旧内容盲目重试。
- Agent 手动改了根 ID 导致断链时，如果同一路径前后两个修订能唯一证明这是一次改名，提供「修复上次改名的引用」；否则提供 Relink 候选。改定义加改所有用法，统一走 `semantic_rename`。

#### 不用猜

- `semantic_query` 用简短字段返回合法符号、成员、可用选择器和可用的新 ID 建议（不预占），支持搜索和分页，默认 20 条。实体成员把 `id: "default"` 放在第一项，标记 `is_default: true` 并给出裸根 `canonical_address`；备选变体给出显式地址，`default` 不进入 ID 建议。视频帧选择器按 `first`、`last` 开头的顺序返回。创建和改名时，唯一性仍由事务验证。
- `semantic_rename` 是唯一的语义多文件改名工具。基础变体的保留 ID `default` 禁止作为改名源或目标。
- 系统提示词中注入一份不超过 320 token 的速查表；当前回合的数据卡最多 20 张，总文本不超过 2,000 token；视觉附件按模型和聊天的既有预算。项目概览给出项目名称、限长的 `description`（若有）、各类别计数和用户明确选中的符号。描述作为项目数据引用，整文件只在 Agent 主动读取时提供。

查询响应返回 `id`、`name`、`aliases` 及规范地址；使用名称或别名匹配时保留全部候选。实体的成员按以下形状排列。

```json
{
  "id": "linxiao",
  "name": "林霄",
  "aliases": ["Lin Xiao", "小霄"],
  "members": [
    { "id": "default", "name": "少年", "is_default": true, "canonical_address": "linxiao" },
    { "id": "elder", "name": "老年", "is_default": false, "canonical_address": "linxiao/elder" }
  ]
}
```

速查表的内容如下，错误示例取自一致性夹具：

| 文件／任务 | 最小示例 |
|---|---|
| `openflow.toml` | 可改 `name/aliases/description/cover`、`[creative_defaults]`（比例、分辨率、帧率、语言）和 `[model_defaults]` 中的成对模型。节点覆盖写 `<params aspect-ratio="9:16" />`。版本、身份与创建来源由应用写入。 |
| 实体 | `<entity id="hero" kind="character" name="阿罗"><alias>Hero</alias><variant id="default" name="日常"><desc /></variant></entity>` |
| 节点 | `<text-gen id="draft" name="Draft"><params provider="p" model="m" /><prompt>@{hero#desc}</prompt></text-gen>` |
| Markdown | `---\nid: script\nkind: script\nname: Script\n---\n## Opening {#s1}\n@{hero}` |
| 画布 | `{"openflowCanvas":true,"version":2,"id":"main","name":"主画布","nodes":[]}` |
| 产出 | 由应用管理，不要直接写 `results/`。 |
| 引用 | `@{hero} = @{hero/default}`；`@{script/s1}`；`@{shot02#first}`、`@{media:imports/a.mp4#last}`。名称及别名用于查询，引用写 ID；输入省略外层标记；改 ID 用 rename；XML 中转义 `&`、`<`。 |

#### 便于编辑的结构

- 每个文件一个对象，文件小，行不长，嵌套浅，顺序稳定。
- 基础变体保留固定 ID `default`，所有备选外观以独立变体 ID 寻址。移除「设为默认」，保持基础引用稳定，也省去交换 ID 时重写全项目引用。用户可编辑基础描述和媒体。
- 主媒体仍取变体内的第一条媒体：这与画廊的拖动排序手势一致，而单条媒体通常只有一行，移动的代价很小。
- 提示词允许多行；参数可以每个属性一行；媒体记录保持扁平。画布 JSON 两空格缩进、键顺序固定、不内联大数据。

### 项目事务、WAL 与会话撤销

**事务。** `ProjectTransaction` 对应一个手势或一个显式命令，由一组补丁组成。补丁有四种，每种都带前提：

| 补丁 | 定位与前提 |
|---|---|
| 结构化字段 | XML 按根、成员和字段定位，Markdown front matter 按键定位，画布按节点 ID 和属性定位；带预期旧值。 |
| 文本区间 | 按区间定位，带预期原文和前后文；用于 Markdown 正文、提示词正文和 Agent 的文本编辑。 |
| 文件创建、删除、移动 | 带预期的文件身份和内容修订（创建时要求目标不存在）。 |
| 媒体入站、出站 | 带路径、内容哈希和回收站条目。 |

单项目写队列按授权 epoch 串行处理事务。每个补丁都在文件的最新修订上验证：互不重叠的修改安全重放；重叠、找不到定位或无法证明位置时视为冲突。采纳、改名和角色绑定在重放后重新校验语义。需要扫描整个项目的操作（如改名）还要核对目录清单和 watcher 代数，发现外部变化时重算或报告。

**写入时机。** 创建时分配 ID 并立即排队写入；带挂载的创建与挂载在同一个事务里。UI 先更新内存，新卡片显示「保存中」。文本输入空闲约 300 ms 或失焦时合并落盘；运行、改名、手动保存、切换项目和执行撤销前先冲刷。拖拽在松开时才写入。每次视口手势结束后，将最终视口合并写到本地状态。写入失败时保留缓冲区，不覆盖磁盘上的版本。

**发布。** 只涉及一个文件的事务直接用 `workspace` 现有的 `write_checked` 原子替换，不写日志；这覆盖了绝大多数打字落盘。涉及多个文件或媒体移动的事务走预写日志：

| WAL 阶段 | 动作 |
|---|---|
| 准备 | 在同一卷上暂存新内容和必要的前后镜像或移动记录，记录事务 ID、路径、文件身份、修订和指纹，持久化意图和目录。逐个文件检查通过后才进入决策。决策前可以取消。 |
| 发布 | 同步写入提交标记，按固定顺序逐个核验并替换，然后同步受影响的目录。内存快照和事件一次性发布。watcher 对在途事务的路径延后读取。 |
| 恢复 | 打开项目并取得租约后，先重放日志。没有提交标记的记录丢弃其暂存；有提交标记的按前后状态幂等地继续完成。发现第三方写入的内容时，保留文件和恢复证据，显示恢复界面，暂停依赖这些文件的写入。完全发布后才清理日志。 |
| 与外部进程 | 租约只串行化 Openflow 自己的写入。Git、编辑器或 shell 可能看到磁盘的中间状态；靠受检替换、前后修订校验和冲突保留来兜底，独立外部进程看不到跨文件的原子性。 |

**撤销栈。** 每个打开的项目会话有一个撤销栈，按发生顺序记录：

- 用户的每个手势或命令：创建、删除、编辑变体、重排媒体、绑定角色、拖线、改名、采纳、版本恢复、画布操作。
- 每个 Agent 回合的全部文件写入，在回合结束时合成一步，菜单显示为「撤销 助手修改 N 个文件」。
- 同一字段或同一文档的连续文本落盘合成一步，直到焦点离开或改动了其他文件。

不进栈的操作包括视口及面板调整、shell 命令改动的文件（经 watcher 获知）、Git 操作和外部编辑器改动。焦点在文本编辑器内时，`Cmd/Ctrl+Z` 只撤销该编辑器自己的历史（包括 IME 组合），与现在的富文本行为一致；焦点不在文本编辑器时作用于项目栈。合并间隔和跨文件事务的取舍见 [Z8](#参考-zed-的实现)。

撤销和重做都在最新内容上应用逆补丁或正补丁，并走同样的发布路径。新的用户操作或 Agent 步骤会截断重做栈。任一补丁冲突时整步都不执行，该项留在栈上，并提示哪个文件被什么改动占用；用户可以选择「丢弃此撤销项」。付费任务不会因撤销而撤回；产出和回收站中的媒体可以随逆补丁恢复。栈最多保留 256 步或 64 MiB 逆补丁，先到为准。关闭项目时清空；跨会话的历史由 Git 提供。

**同时编辑。** 用户和 Agent 改同一文件的不同字段时，按字段自动合并。改同一字段时，后到的一方冲突：Agent 收到冲突和当前内容；用户在 Inspector 或编辑器中看到「已被助手修改」，可以对比差异后选择「保留我的」或「采用磁盘版本」，选择后重新核对修订。

### Git 提交、历史与恢复

**提交。** 创建项目相当于在根目录执行 `git init` 并提交，默认分支 `main`，初始提交包含清单、忽略规则和空画布 `canvases/main.json`。不需要系统安装 Git。

| 触发 | 条件 | 提交标题 |
|---|---|---|
| 创建项目 | 总是 | `Initialize project` |
| Agent 回合第一次写文件之前 | 工作树相对 HEAD 有改动 | `Auto: before assistant edit` |
| 关闭项目 | 工作树相对 HEAD 有改动 | `Auto: on close` |
| 项目进入空闲满 5 分钟 | 工作树相对 HEAD 有改动 | `Auto: on idle` |
| 已确认的级联运行启动前 | 工作树相对 HEAD 有改动 | `Auto: before cascade` |
| 用户「创建检查点」 | 有改动；标题可编辑 | `Checkpoint: <标题>` |
| 版本恢复后用户选择提交 | 有改动 | `Restore: <短提交号>` |

自动提交使用 `Openflow <openflow@localhost>` 身份；手动提交使用应用设置中的身份，未设置时同样用这个本地身份。没有差异就不提交。提交前先冲刷待写事务，基于稳定的文件修订生成树。若检测到外部暂存的改动、未完成的合并或 HEAD 在此期间变化，提示用户先在外部完成操作，不提交。提交发布后，把本次提交的路径在索引中更新为新 blob，其他索引条目保持不变，这样外部 `git status` 看到的状态正确。索引和 HEAD 用锁文件和预期引用值发布；断电时依据日志中记录的前后版本核对，遇到陌生状态要求用户处理。应用只读取授权的本地 Git 对象，拒绝链接、子模块工作树写入和不安全路径，不运行仓库 hooks 和外部过滤器。

**空闲和级联。** 自最近一次项目内用户操作、Agent 回合结束或受管文件变更起计时 5 分钟。用户手势或 Agent 回合仍在进行时不算空闲。每次进入空闲只检查一次。级联在确认之后、首批任务发出之前检查一次，后续层沿用这次检查点。历史面板默认折叠相邻的自动检查点，可展开逐条浏览和恢复；手动提交与外部提交保持单独显示。

**与撤销的关系。** 两者互补：撤销栈是会话内、细粒度的，关闭项目即清空；Git 是跨会话的持久历史，粒度是检查点。

**版本历史。** 按当前 HEAD 可达的提交分页显示标题、时间、作者和短提交号。选中一个提交，显示文本文件的新增、删除和修改差异；只读预览会显示相关媒体当前是存在、在回收站还是已清除。恢复单个文件或整个项目都是一个先预览、再确认的 `ProjectTransaction`：从选定的树中读取 blob，基于当前修订打补丁写回工作树，并处理媒体；之后由用户决定是否创建检查点。HEAD、分支和受管目录以外的文件不动。整项目恢复会列出目标版本中不存在、将被删除的受管文本。有冲突或未提交改动时，可先建检查点。恢复本身可以撤销。应用不做 reset，也不替用户执行 pull、merge 或 checkout。

**外部 Git 操作。** 识别外部 checkout、pull 带来的 Git 锁和 HEAD、索引变化，等其稳定后批量重扫受管文件；在 Git 锁未释放期间显示「更新中」，继续接受编辑缓冲，发布前检查修订。watcher 可能漏报，所以在窗口重新获得焦点、提交、恢复或清理之前核对 Git 引用和监视代数。出现合并冲突时，保留源码，识别 Git 的未合并索引状态，标出 XML、Markdown、JSON 中冲突标记的区间，诊断为 `git_conflict`，相关源不进入可运行的图；修好原文后重新索引即恢复。应用自写的回声只在路径、身份和修订都吻合时才抑制，Git 引用变化单独处理。

**旧版本引用的媒体已不存在。** 恢复时按原路径和哈希在回收站中查找，还在就一并恢复；已清除的保留引用，显示「媒体缺失」并允许重新链接，诊断为 `media_purged`。外部 checkout 恢复出的引用也可以用同一个命令从回收站恢复媒体：工作树稳定后，唯一匹配的条目自动恢复，有歧义时让用户选择。

### 媒体回收站

**何时检查。** 管理的媒体路径一经分配就不可变，替换图片或采纳新 take 总会产生新路径。以下操作会触发引用检查：变体移除或换图、节点或实体删除、旧 take 被新采纳的取代、候选未被采纳。

**引用根。** 判定一个文件是否无人引用时，检查当前清单封面、所有当前符号、所有画布、场景中的受管媒体、当前 Git HEAD 的文本树、运行中任务的输入，以及日志中未完成的文件移动。HEAD 的引用集按提交 ID 缓存，HEAD 变化时在后台重算。按项目相对路径精确计数，内容哈希只用于核验，不同路径的引用不合并计算。HEAD 仍引用、而工作树已不引用的媒体留在原位，等下次提交或 checkout 后重新判定。冲突、损坏的文件或读不出 HEAD 导致无法证明零引用时，推迟处理。

**入站。** 在同一个事务中核对路径、内容哈希、修订和引用代数，然后把文件移到 `.openflow/trash/files/<trash-id>/<basename>`，并写入 `.openflow/trash/entries/<trash-id>.json`：`version`、`original_path`、`blake3`、`size`、`reason`、`removed_at`（UTC），以及适用时的 `symbol` 和候选标识。撤销栈中的项通过回收站 ID 引用媒体，不阻止入站。撤销会把文件从回收站移回原处；新的冲突在整个事务的预检中发现。原路径已被外部换成不同内容，或回收站中有同路径的多个条目时，给出诊断让用户选择。

**候选。** 任务结束后，没有被采纳的候选直接进回收站，并按入站时间开始 7 天计时；候选界面仍从回收站路径浏览它们，并显示剩余天数。采纳某个候选时，在同一事务中把它移回 `media/outputs/` 并写产出记录。

**清除。** 入站满 7 天即到期。只在打开和关闭项目时检查，不用空闲定时器。永久删除前重新核对 HEAD、工作树、活动任务和日志；已被重新引用的条目恢复或保留。手动「立即清空」显示条目数、字节数和会因此失效的候选，确认后执行。撤销栈在项目关闭时清空，所以自动清除不会让任何撤销项失效；手动清空后受影响的撤销项在执行时报 `media_purged`。回收站页面显示占用空间、原因和剩余天数。任务历史只在媒体可用期间提供可操作的预览，过期后保留任务结论。

### 调度、快照与 Agent

**调度。** `app` 按所选目标的依赖图生成确定的分层顺序，跳过可复用的产出和可用的锁定产出，报价复用 `AppHandle::quote_generation`。确认前列出节点数、跳过项、已知报价和未知费用；确认后绑定计划修订、授权范围和额度；级联启动时按[检查点规则](#git-提交历史与恢复)先保存脏工作树。「自动级联」对已确认范围逐层自动采纳；「逐层审批」每层完成后等待用户选择候选、调整时间标记，再重算下一层。计划扩大或价格越界时重新确认。失败只阻断它下游的分支，成功的候选保留。取消会停止未提交的任务，并尝试取消进行中的任务。迟到的结果只存为候选；采纳时核对当前配方、锁定状态和产出基线，用户明确选用旧结果时显示为过时。

**任务记录。** `.openflow/tasks/<task-id>.json` 保存 `project_id`、状态（pending、running、提交结果未知、ready、failed、cancelled、adopted）以及固定下来的 provider、模型、编译文本、参数、源摘要、输入摘要、checkpoint 和候选清单。恢复时先核对 `project_id` 与清单的 ID，再按项目权限走现有 checkpoint 和幂等投递；没有远端确认时不重复付费。缓存按字节预算过期和淘汰。

**快照。** `app` 消费文件批次、目录变化和媒体事实，在后台更新按成员结构共享的 `Arc<SemanticSnapshot>`，通过事件推送项目 epoch、单调版本号、快照和变化的路径与符号。错过事件、切换项目或重开面板时，用 `semantic_snapshot()` 取当前值；旧任务的结果丢弃。UI 同步读取预先计算好的显示名、规范地址、全拼、首字母及别名，按前缀、整词命中和 `nucleo-matcher` 子序列分数排名，最多 50 条（[Z3](#参考-zed-的实现)、[Z6](#参考-zed-的实现)）。hover、诊断和下划线使用同一快照，并核对源码修订。缩略图和帧预览按路径、版本和尺寸请求，先显示占位。输入时先在编辑块内扫描，后台编译再更新实际结果。渲染过程不做 I/O，不编译。索引覆盖所有受管文件，不论是否打开；`.openflow/` 下的变化不触发语义更新。

**Agent。** 在跨平台的 workspace 文件工具（`adapters/canvas_tools.rs` 中的 `write`、`edit`）上接入修订校验、事务和诊断返回，不把这部分放在仅 macOS 的执行 host 里。macOS 上 patch 工具的写入走同一入口。权限内的 shell 修改经 watcher 获知。新增的语义工具只有 query 和 rename；现有画布工具保留，用于布局和挂载，其命令同样走项目事务。Agent 消息中的引用按回合冻结数据卡和授权媒体。模型回复中的引用先诊断，由用户明确应用到节点。项目会话从 `.agent/sessions/` 移到 `.openflow/sessions/`，附件和提及快照从 `.agent/attachments/`、`assets/chat/` 移到 `.openflow/attachments/`；项目指令和技能仍在 `.agent/`。

### 用户体验与交互流程

编辑器、历史和预览遵循同一[引用源码与界面呈现](#引用源码与界面呈现)契约。

遵循[布局](../../design/LAYOUT.md)、[交互模式](../../design/PATTERNS.md)、[页面规格](../../design/SCREENS.md)和[控件指南](../../design/UX_GUIDELINES.md)，使用共享控件、主题、现有拖拽阈值、焦点规则和本地化。面板、补全菜单、Chip 和搜索列表分别参考 [Z9、Z1、Z2、Z10](#参考-zed-的实现)。编辑始终在停靠区域完成；只有需要确认的操作才用覆盖层。

#### 布局与尺寸

| 区域 | 规则 |
|---|---|
| 左栏 | 页签：文件、大纲、素材、技能、库。「素材」只浏览原始媒体文件（项目的 `media/imports/` 和全局素材库）；「库」列出有 ID 的语义对象。库页签单独记忆宽度：默认 280，范围 220–420。其他页签沿用 180–420、默认 232。 |
| 右栏 | 页签：Inspector、助手。宽度 320–640，默认 400，项目内记忆宽度和当前页签。新建、双击或选中 `ref` 卡时自动切到 Inspector；助手中正在运行的回合不受影响，也不抢焦点。 |
| 中心 | 至少 420。 |
| 960×700 | 三栏最小宽度之和（220 + 420 + 320）加上分隔线已超过 960，所以 Inspector 打开时左栏自动折叠，中心约 640、Inspector 320。此时用 `Cmd/Ctrl+B` 或命令面板打开的库按现有 Compact 规则以覆盖层出现；开始从库中拖动时覆盖层自动收起，露出画布。Inspector 关闭后，自动折叠的左栏恢复。用户手动折叠的面板不会自动重开。 |
| Inspector 纵向 | 700 高的窗口扣除顶栏 44、页签条 34、状态栏 24 后约 598。实体编辑器依次为：名称和类别 72、变体页签 34、描述约 120、媒体网格两列约 290、「被 N 处引用」40，合计约 556，超出时整体滚动。 |

#### 流程

| 流程 | 入口、操作与结果 | 状态与键盘 |
|---|---|---|
| 新建项目 | 新建表单收集名称、可选描述、目标空目录和创作默认值。比例、分辨率、帧率预填 16:9、1080p、24 fps，语言预填当前界面语言。 | 验证字段与目录成功后创建清单、初始画布和 Git 提交，再出现在最近项目。 |
| 首页项目卡 | 通过已授权项目的清单展示名称、可选描述与封面。无封面、文件缺失或解码失败时，展示用项目 ID 固定种子的生成封面。 | 目录不可用时沿用登记中的名称和上次打开时间，提供重新定位入口。 |
| 浏览库 | 左栏「库」。顶部是类别筛选（实体各类别、文档、生成节点）和搜索框，支持中文、全拼和首字母；下面是虚拟化的缩略图卡片网格。 | 空库：「新建实体」和「导入图片」两个入口。无结果：「清除筛选」。刷新时保留当前选择；缩略图先显示占位。方向键在卡片间移动，Enter 打开 Inspector。 |
| 库内快速新建 | 点「新建」或命令面板「新建实体」，在库顶部展开一行：名称、类别 Chip、图片投放区。Enter 写入文件并生成卡片，选中它，切到 Inspector 并聚焦名称。 | 名称为空时 Enter 不可用并提示。Escape 收起该行，保留搜索词。写入中卡片显示「保存中」，并向辅助技术播报。没有指针时，投放区可用 Space 打开文件选择器。 |
| 拖入图片批量新建 | 把系统图片拖到库上，按文件名和当前类别预填名称，确认后每张图建一个实体。 | 逐项显示导入中、ID 冲突（自动加后缀）和失败原因，失败项可重试。键盘用文件选择器多选。 |
| Inspector 编辑实体 | 依次为名称和类别、可内联编辑的别名、变体页签、描述、媒体网格、「被 N 处引用」。基础变体页签固定第一位，可以修改显示名、描述和媒体，不能删除或改 ID；备选变体可重命名和删除。描述失焦或空闲 300 ms 写入，拖动媒体调整顺序，第一张为主图。 | 多选时显示数量和批量操作。媒体网格的键盘菜单提供上移、下移、设为主图。保存状态显示在面板标题；冲突时显示「已被助手修改」，提供对比、保留我的、采用磁盘版本。离开选中项前先提交缓冲。 |
| 挂载到画布 | 把库卡片或 Inspector 标题拖到画布空白处，在投放点（世界坐标）创建 `ref`。多选拖动时按库中顺序在投放点排成一行，作为一个撤销步骤。 | 键盘：选中卡片后菜单「添加到画布」，放在视口中心；也可复制后在画布粘贴。投放目标高亮说明会发生什么；Escape 或拒绝投放不写入任何内容。 |
| 拖入提示词 | 拖到任一提示词或文档编辑器，在插入点写入引用 Chip；拖到生成卡片的正文，在其提示词末尾追加引用，并先预览改动；拖到输入把手，打开角色选择器。 | 键盘在编辑器中输入 `@` 得到同样的结果。 |
| 画布上新建 | B2 菜单、双击空白处或键盘打开「添加节点」，选「新建实体 → 人物／地点／…」，在一个事务中创建 XML 和 `ref`，打开 Inspector 并聚焦名称。把系统图片拖到画布时弹出小菜单：「媒体节点」或「从图像新建实体」；导入、语义文件和挂载是一个撤销步骤。 | 操作中途取消不会留下半个事务。 |
| 编辑生成节点 | 卡片显示名称、类型、当前采纳的结果、状态和运行按钮；还没有结果时显示占位。Inspector 按所选模型的参数 schema 生成表单，换模型后标出不再兼容的字段并提供修复。提示词编辑器有 Chip、跳转到来源、行内诊断和「预览编译结果」：实际文本、已绑定槽位、未绑定原因。image-gen 的 Inspector 提供全景、布光和多角度预览，采纳取景图时导入并绑定为结构输入（决策 17）。 | 改配方后旧结果仍可预览，状态变为「过时」。点击状态徽标查看原因：自身配方变化，或哪个上游待更新。锁定徽标表示级联跳过、采纳需先解锁；解锁后重新评估，不会自动运行。 |
| 选择候选 | 卡片显示运行中、待验证、待选择或失败，并给出可用的重试。打开候选条：每个候选的预览、时间、费用、回收剩余天数和「采纳」。采纳更新所有挂载，并进入撤销栈。 | 方向键切换候选，Enter 采纳。 |
| 级联运行 | 运行栏先列出受影响的节点、可复用或锁定而跳过的项和费用，用户选择「自动级联」或「逐层审批」。逐层审批在每层后停下，可继续、取消、选择候选和调整时间标记。 | 显示跳过和阻断的原因，点击可定位到相应节点。 |
| 名称和 ID | Inspector 内联编辑 `name` 和别名，独立显示 ID；允许重命名的对象提供「改 ID」，项目 UUID 与基础变体 ID 只读。画布列表和文件树以名称为主，次行或提示显示真实 ID／路径。创建文件取对象 ID，建议的项目包名取项目名称的 ASCII 短名，用户仍可在系统保存面板选择显式导出路径。 | 普通改名只更新定义；「改 ID」先预览会更新的引用及物理文件名，确认后走 `semantic_rename`。复制路径返回实际路径；未受管文件沿用文件系统操作。 |
| 断链修复 | 目标缺失的卡片显示 ID 和「重新链接」；媒体缺失显示路径，以及「从回收站恢复」（条目还在时）或「替换」。重新链接打开按类型过滤的候选列表，「只改这张卡」与「改所有引用」是两个入口。 | 删除语义源时显示引用数量，执行后提供 8 秒撤销提示；画布上删除只解除挂载。 |
| 文档编辑 | 从库或文件树打开文档到中心页签，源码和富文本模式共享引用 Chip。输入 `@` 打开补全：上下键预览，`/` 进入成员，`#` 选内置选择器，Enter 插入，Escape 回到原焦点。 | 失效引用显示合法替代；代码区中的 `@{` 保持为文字。 |
| 与助手协作 | Inspector 的「发送到助手」把当前对象加入助手的输入草稿并切到助手页签。助手回复中的引用可以预览；应用到节点需要用户确认。库、画布和编辑器使用同一套地址；任何跳转都不打断正在进行的输入。 | — |
| 版本历史与回收站 | 顶栏「版本历史」（Git 检查点）与「对话历史」（助手会话）是两个独立入口。版本历史在停靠面板中列出检查点，默认折叠连续的自动检查点，打开只读差异，选择恢复范围；回收站显示占用、原因和剩余天数，支持单项恢复和确认后清空。 | 全部可用键盘操作；恢复可以撤销。 |

## 接口契约

以下只列新增的公开边界；对已有接口的改造见实施计划。核心只持有不可变值，私有字段的类型通过构造函数建立。所有字段级来源区间都关联路径和修订。

```rust
pub struct SymbolId { }
pub struct Target { }
pub struct SourceFile { }
pub struct MarkdownSourceView { }
pub struct FileDelta { }
pub struct SemanticUpdate { }
pub struct SemanticSnapshot { }
pub struct ResolvedTarget { }
pub struct ReferenceEffect { }
pub struct CompilePlan { }
pub struct ModelSchema { }
pub struct MediaFacts { }
pub struct MediaFactRequest { }
pub struct Diagnostic { }
pub struct RenamePlan { }

#[non_exhaustive]
pub enum RenameSubject {
    Reference(Target),
    Canvas(SymbolId),
}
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
pub fn complete(snapshot: &SemanticSnapshot, query: CompletionQuery<'_>) -> Vec<CompletionItem>;
pub fn hover(snapshot: &SemanticSnapshot, target: &Target) -> Result<HoverData, Diagnostic>;
pub fn definition(snapshot: &SemanticSnapshot, target: &Target) -> Result<SourceLocation, Diagnostic>;
pub fn code_actions(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair>;
pub fn resolve(snapshot: &SemanticSnapshot, target: &Target) -> Result<ResolvedTarget, Diagnostic>;
pub fn reference_effect(target: &ResolvedTarget, form: &Target, consumer: Consumer, model: &ModelSchema) -> ReferenceEffect;
pub fn compile(snapshot: &SemanticSnapshot, node: &SymbolId, schema: &ModelSchema, facts: &MediaFacts) -> CompileResult;
pub fn plan_rename(snapshot: &SemanticSnapshot, from: &RenameSubject, to: &SymbolId) -> Result<RenamePlan, Diagnostic>;
pub fn plan_run(snapshot: &SemanticSnapshot, targets: &[SymbolId]) -> Result<RunLayers, Diagnostic>;
```

| 公共值 | 读写契约 |
|---|---|
| `SourceFile`、`FileDelta` | `SourceFile::new(path: String, revision: String, bytes: Arc<[u8]>) -> Self`，`FileDelta::remove(path: String) -> Self`。增量包含有效源、无效源的诊断或删除。`MarkdownSourceView` 持有同一修订的 front matter 字段、标题、锚点和允许扫描的正文区间。 |
| `SpannedReference`、`Target` | 暴露原文、各段区间、规范地址，或首要错误及期望的 token。`Target::as_str(&self) -> &str` 返回规范地址。 |
| `SemanticUpdate` | 一个一致批次中的文件增删、目录修订和媒体事实结果。结果带原请求的版本，过时的值由调用方丢弃。 |
| `SemanticSnapshot` | `version(&self) -> u64`、`diagnostics(&self, path: &str) -> &[Diagnostic]`、`references(&self, target: &Target) -> &[Usage]`、`freshness(&self, node: &SymbolId) -> Option<Freshness>`、`symbols(&self) -> impl Iterator<Item = &SymbolRow>`。用途项包含来源、区间、角色和目标。 |
| `CompletionQuery`、`CompletionItem` | `CompletionQuery::new(source: &str, cursor_byte: usize, limit: usize) -> Self`。结果含插入区间、规范地址、标签、类别、命中区段和预览描述符。非法的光标偏移返回空列表。 |
| `ResolvedTarget`、`RenamePlan`、`RunLayers` | 目标提供显示信息、定义位置和投影。改名计划给出带期望修订的最小源码改动，画布与产出记录的使用处由 `app` 补充。改画布 ID 也通过该工具，事务改根 ID 和文件名，重键项目本地状态及已打开的页签；画布 ID 不进入 DSL 根命名空间。运行计划提供有序的节点 ID、复用和跳过原因。 |
| `ModelSchema` | 由模型选择、模式、目录版本、参数规则、组合约束、输入角色和容量限制构成。生成和预览使用同一个 adapter 版本。 |
| `MediaFacts`、`MediaFactRequest` | 请求由路径、修订和事实类别组成；结果是 MIME、大小、源摘要、尺寸、时长、帧时间表的子集，或类型化错误。 |
| `ReferenceEffect` | 输出 `PromptPart` 文本或槽位片段、候选槽位及其回退顺序、参数效果和诊断。候选槽位带角色、源身份、变换和是否必须。 |
| `CompilePlan` | `node(&self) -> &SymbolId`、`fingerprint(&self) -> &str`、`prompt(&self) -> &[PromptPart]`、`slots(&self) -> &[BoundSlot]`、`params(&self) -> &TypedParams`、`diagnostics(&self) -> &[Diagnostic]`。槽位含编号、角色、来源链、变换和期望摘要。 |
| `Diagnostic` | 诊断码、严重度、UTF-8 半开区间、文件修订、关联项和可选的定点修复。工具层转换为从 1 起的行列。 |

```rust
impl AppHandle {
    pub fn semantic_snapshot(&self) -> Result<Arc<SemanticSnapshot>, AppError>;
    pub async fn commit_project_edit(&self, edit: ProjectTransaction, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub async fn undo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn redo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn rename_symbol(&self, from: RenameSubject, to: SymbolId, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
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

- `app` 向 `ui` 重导出 `SemanticSnapshot` 和语言服务函数（补全、hover、定义、code action），`ui` 在主线程同步调用它们，只做有界查询。
- `preview_compilation` 由 `app` 收集完媒体事实后才结束，结果只会是 `Ready` 或 `Invalid`。
- `ProjectTransaction::new(project, patches)` 接收项目 epoch 和有序补丁，补丁形状见[项目事务](#项目事务wal-与会话撤销)。回执含事务 ID、版本、影响的路径和撤销、重做状态。
- 报价带运行范围、上下游版本和价格上限。版本历史以固定的 HEAD 为分页游标。恢复计划带目标提交、期望版本、增删的文本和媒体处置。回收站列表带占用、状态和到期时间（UTC）；清空授权包含项目、条目和确认时的摘要。
- 预览、报价、分层执行、恢复扫描和历史查询都是可取消的任务；日志一旦持久决策，就完成发布或留在可恢复状态。逐层审批使用现有的 app 审批接口，携带候选列表。

### 所需端口

| 提供方 | 所需能力与测试替身 |
|---|---|
| workspace | `read/list/watch`；多文件安全发布 `publish_batch(batch, cancel)` 和 `recover_project()`；本地 `init_repository()`、`checkpoint_tree(expected_head, entries)`、历史分页和读取 blob。测试用临时授权根，注入断电和文件身份替换。 |
| text | `scan_markdown(source)` 返回 front matter 字段、标题、锚点和可扫描引用的区间。测试提供固定区间。 |
| media | `probe_facts(source, requirements, cancel)`，以及现有可取消 `extract` 的新请求类型。模拟器分别记录探测、解码和物化的次数。 |
| providers | `model_schema(selection)`、`render_generation(parts, slots, parameters)`。脚本化 provider 核对消息、附件、槽序和实际请求。 |
| agent | 现有文件工具传入预期修订并接收限量诊断；语义工具 query 和 rename。测试捕获同一写入者的操作和冻结的卡片。 |

富文本库通过宿主提供通用的行内装饰区间和动作，语义 Chip 保留原文。核心编译和诊断只接受上述端口返回的值，不回调、不等待。这些结构跨任务传递，需要 `Send + Sync`。磁盘、Git、解析、编码和网络工作都在后台；UI 只做有界的同步查询。进度沿用 `types` 的任务事件，覆盖扫描、事实收集、暂存、提交、恢复、采纳和最终结果。

### 事件与错误

`app` 发布 `SemanticSnapshotChanged { project, version, snapshot, paths, symbols }`、`ProjectHistoryChanged { project, version, can_undo, can_redo }`、`ProjectEditConflict { project, transaction, paths }`、`RepositoryChanged { project, head, status }` 和 `ProjectTrashChanged { project, version }`。订阅者落后时从快照恢复。

| `project_model.` 下的稳定码 | 条件 |
|---|---|
| `unsupported_project`、`invalid_manifest`、`invalid_xml`、`invalid_markdown`、`invalid_schema` | 格式或结构错误。引用专用码见 DSL 一节。 |
| `identity.invalid_alias` | 别名存在重复、控制字符、无内容或超出长度／数量限制。 |
| `identity.duplicate_search_name` | 同类别对象存在重名或同名别名。信息诊断，附各自定义位置和 ID。 |
| `entity.default_variant_missing`、`entity.default_variant_duplicate` | 缺少基础变体，或实体定义了两个以上的 `default` 变体。 |
| `xml.unknown_attribute` | XML 字段使用了未知属性，包含旧实体属性 `default-variant`。 |
| `manifest.unknown_key`、`manifest.required_field`、`manifest.invalid_value` | 清单有未知键、缺失必填字段或值不合法。 |
| `manifest.unsupported_version`、`manifest.model_pair`、`manifest.identity_changed` | 格式版本不可用、模型对不完整或清单身份意外改变。 |
| `manifest.read_only_field` | 写入试图修改由应用维护的版本、身份或创建来源字段。 |
| `generation.invalid_creative_default` | 适用的项目创作默认值无法通过选定模型和模式的参数校验。 |
| `upstream_source_invalid` | 依赖的源文件当前有语法错误，使用的是其上次有效版本，不能编译和运行。 |
| `duplicate_id`、`dependency_cycle`、`missing_output`、`output_owner_conflict`、`output_unverified` | 根或成员冲突、生成环、没有可用产出、产出归属冲突、没有运行记录。 |
| `model_unavailable`、`invalid_parameter`、`required_slot_unavailable`、`limit_exceeded` | 运行前预检失败。 |
| `implicit_slot_dropped`、`no_variant_media` | 隐式槽回退的警告；变体缺媒体的提示。 |
| `revision_conflict`、`recovery_required`、`stale_plan`、`cancelled` | 写入、恢复、运行计划或取消。 |
| `git_conflict`、`git_unavailable`、`media_purged` | 合并或暂存冲突、仓库不可用、媒体已清除。 |

UI 把诊断码、状态和操作映射到 en、zh-CN 文案。日志只记录级别、计数、时长、阶段和稳定码，不记录路径、作品名、提示词、凭据或原始远端错误。不兼容的格式改动需要升级 `schema_version`。

## 对其他模块的要求

- [app](app.md)、[workspace](workspace.md)、[canvas](canvas.md) 共享同一条写入和撤销路径，Git 历史与文件补丁明确协调。
- [text](text.md) 与 [ui](ui.md) 保留原文和区间；UI 不绕过 `app` 读文件。
- [providers](providers.md) 提供参数 schema 和槽位渲染；[media](media.md) 提供可取消的事实查询和物化。
- [agent](agent.md) 的文件工具返回修订和语义诊断；工具、显示和富文本编辑互不隐式格式化。
- [trumanmap](trumanmap.md) 的场景文件移到 `scenes/<scene-id>/scene.json`。

## 验收与测试

- 清单基础夹具为 [valid.toml](../fixtures/project-manifest/valid.toml)。[cases.toml](../fixtures/project-manifest/cases.toml) 的每个用例独立替换其中一行并核对诊断码和字段。覆盖有效字段、未知键与版本、缺失和非法 ID、日期、越界封面、非法默认值、半组模型对和误放本地状态。另验证已登记 ID 的副本与重新定位、遗留任务隔离、缺失封面回退及只让使用默认值的配方失效。
- 对 XML、Markdown、清单、产出记录和画布做合法与非法样本快照，覆盖 Unicode 和转义的区间、代码区排除、路径和 ID 歧义、成员改名和文件移动。打开旧项目时零写入。
- 策略表的每一行、每种消费者都有 `insta` 快照，覆盖视觉开关、术语表、重复引用、音频模式、容量和回退；用假 provider 比对预览与实际请求。预算超限时零提交。
- 在三个平台上测试 VFR、尾帧和片段。陈旧判断零解码；编辑无关变体、摘要、时间标记标签或画布布局不会让无关节点变旧。元数据相同的 watcher 替换会使摘要失效。源文件出现语法错误时，引用仍按上次有效版本解析，依赖节点显示 `upstream_source_invalid`。
- 在 WAL 每个步骤注入崩溃；测试外部重叠和不重叠的编辑、对未打开画布的改名、跨面板撤销、Agent 回合撤销、Git 锁和冲突标记、版本恢复。断电恢复后不会发布半批事件。在没有系统 Git 的环境测试，验证 HEAD 引用保护、到期清除和手动清空，所有仍被引用的媒体都保留。
- 模拟付费响应未知、重启恢复、迟到的任务、分支失败和取消，确认不会重复提交。验证候选的采纳与撤销、引用计数和回收剩余天数。
- UI 集成覆盖键盘和 IME、即时创建、拖入提示词、多选、窄窗口焦点、Inspector 与助手切换、回收站和版本历史、事件版本落后。生成 en 和 zh-CN、明暗两种主题、1280 宽和 960×700 下的相关快照。

性能在 release 构建下测 p95：macOS 用 Apple Silicon 加 SSD，Windows 和 Linux 用 CI 参考机，分别报告。夹具包含 5,000 个文件／20 MiB 文本、5,000 个符号，压力组 30,000 个成员。

| 预算 | 验证方法 |
|---|---|
| 补全：5k 符号 <2 ms，30k 成员 ≤5 ms | 回放 1,000 次中文、路径、全拼和首字母查询，每次最多 50 条，计入光标解析和排名，无 I/O。 |
| hover 和诊断查询 <1 ms | 同一夹具，单次查询。 |
| 打开 5k 文件的项目：首个快照冷启动 ≤1.5 s，热启动 ≤600 ms，常驻增量 ≤96 MiB | 分别记录冷热，含 Markdown 和 XML，不哈希、不解码媒体。读完清单并完成日志恢复后，100 ms 内显示可交互的外壳。 |
| 单文件增量更新 ≤20 ms；5k 反向扇出 ≤250 ms | 前者为 <16 KiB 且影响 ≤50 个节点的文件，后者为全扇出压力。记录克隆的记录数、共享的未改记录数和对 UI 帧的影响。 |
| 单节点编译（事实已缓存）≤5 ms | 含 50 个引用和 16 个槽位的节点。 |
| 输入回显 ≤16.7 ms；小文件落盘 ≤50 ms | 文件 <16 KiB，从停止输入 300 ms 后开始计时，含目录同步。注入 250 ms 的磁盘阻塞时，输入回显仍在下一帧内完成。 |
| 重复的陈旧查询零媒体读取 | 按文件统计读取字节、事实探测和帧解码次数。在 16 KiB 和 1 GiB 两组语料上比较 SHA-256 与 BLAKE3 的冷读速度。 |
| DSL：单个引用 <2 µs；1 MiB 稀疏文本扫描 <0.8 ms | Criterion，覆盖合法和错误样本；输入加倍并密集填充 `@{` 时，记录耗时和内存，检查是否线性。 |

## 实施计划

基线为 `c90e88e`，路径相对仓库根。标「新增」的测试随任务创建。每个任务只编辑它列出的文件；同一阶段内依赖不同、文件不重叠的任务可以并行。新旧路径在 5A 之前并存，5A 一次切换并删除旧代码，所以每个任务合并后 `cargo test --workspace` 都保持通过。依赖变更都会改 `Cargo.lock`，因此只有表中列出 `Cargo.lock` 的任务可以增删依赖，这些任务按依赖链串行。

难度：「难」表示跨模块、新公共接口、涉及并发或性能关键；其余为「简单」。任务中的「参考 Zn」指向[参考 Zed 的实现](#参考-zed-的实现)，其中 GPL/AGPL 的行只能借鉴设计，不得复制代码。

| 任务 | 难度与依赖 | 文件所有权与交付 | 独立验证 |
|---|---|---|---|
| 0A LLM 编辑评测 | 简单；无 | 新增最小 `crates/project-model`、`Cargo.lock` 中的评测依赖、`docs/migration/evals/project-model/{tasks.md,cases.json,fixtures/,sheets/,runs/,results.md,run.py}`、`crates/project-model/{tests/format_eval.rs,tests/evaluation/,tests/fixtures/evaluation/,examples/format_diagnostics.rs}`。单模型评测，模型运行与解析评分分开；评分测试和修复诊断共享解析器。 | `cargo test -p project-model --test format_eval` 根据记录复现 `results.md`；已据完整第一轮确定 XML（决策 14）。 |
| 1A 核心格式 | 难；0A | `Cargo.toml`、`Cargo.lock`，扩充 `crates/project-model/Cargo.toml`、`src/project_model.rs`，新增 `src/schema.rs`、`src/contracts.rs`。登记核心实现依赖（含 `pinyin`、`deunicode`、`blake3`、`nucleo-matcher` 和测试依赖）。严格清单 schema、创作默认值与成对模型、固定基础变体、实体和节点 XML、产出记录、UUID v7 项目 ID、语义对象 ID 转写、名称与别名的 schema，以及所有命名空间内的 ASCII 文件名。 | 新增 `crates/project-model/tests/formats.rs` 及清单一致性夹具快照；`cargo test -p project-model --test formats`。 |
| 1B DSL | 难；1A | 新增 `crates/project-model/src/syntax.rs`、`tests/reference_language.rs`、`tests/reference_examples.json`、`benches/references.rs`、`fuzz/Cargo.toml`、`fuzz/fuzz_targets/references.rs`；修改 `src/project_model.rs` 以接线。 | `cargo test -p project-model --test reference_language`；`cargo bench -p project-model --bench references`；在 fuzz 目录运行 `cargo fuzz run references`。 |
| 1C Markdown 源码范围 | 难；1A（锁文件顺序） | `Cargo.toml`、`Cargo.lock`、`crates/text/Cargo.toml`、`crates/text/src/text.rs`、`crates/text/src/contracts.rs`，新增 `crates/text/src/markdown.rs`。用 `markdown =1.0.0` 的 mdast 位置和 `yaml-rust2` 返回 front matter、标题锚点和可扫描区间。 | `cargo test -p text`，覆盖 front matter、锚点和代码区跳过。 |
| 2A 工作区事务 | 难；无 | `crates/workspace/src/{workspace,files,operations,contracts,watch,settings}.rs`，新增 `crates/workspace/src/journal.rs`、`crates/workspace/tests/project_journal.rs`。稳定的目录清单、多文件发布、修订、恢复和故障注入。为项目 ID 登记及本地状态提供受检读写。参考 Z7。 | `cargo test -p workspace --test project_journal`，覆盖同步、重启和外部替换。 |
| 2B 本地 Git | 难；2A、1C | `Cargo.toml`、`Cargo.lock`、`crates/workspace/Cargo.toml`、`crates/workspace/src/{workspace,contracts,watch}.rs`，新增 `crates/workspace/src/repository.rs`、`crates/workspace/tests/project_repository.rs`。Z11 只说明与 Zed 的差异。 | `cargo test -p workspace --test project_repository`，在三个平台 PATH 中没有 Git 的环境运行 init、commit、索引更新、历史、读 blob 和外部锁测试。 |
| 2C 编译、依赖图与语言服务 | 难；1B | `crates/project-model/src/{project_model,contracts}.rs`，新增 `src/{compiler,graph,language}.rs`、`tests/compile_policy.rs`、`benches/semantic_snapshot.rs` 和策略快照。按字段继承创作默认值，确定内容语言、基础变体别名以及跨来源帧引用依赖。参考 Z3、Z4、Z5、Z6。 | `cargo test -p project-model --test compile_policy`；`cargo bench -p project-model --bench semantic_snapshot`。 |
| 2D 媒体事实 | 难；无 | `crates/media/src/{media,playback,contracts}.rs`、`crates/media/src/playback/{macos,windows,linux}.rs`，新增 `crates/media/tests/semantic_media.rs`。 | `cargo test -p media --test semantic_media`，各平台真实夹具和假后端，覆盖 VFR、edit list、黑帧与重复帧。 |
| 2E Provider 参数 schema 与槽位渲染 | 难；2C | `crates/providers/src/{providers,contracts,media,builtin,template}.rs`，新增 `crates/providers/tests/semantic_requests.rs`。完整参数 schema 首批覆盖内置 adapter；插件可在清单声明，未声明的模型禁止生成。`model_catalog.json` 只是文本模型目录，不改。 | `cargo test -p providers --test semantic_requests`，验证继承与覆盖在参数 schema 中的校验、非法默认值诊断和中立片段渲染。 |
| 2F 画布版本 2 | 难；无 | `crates/canvas/src/{canvas,contracts,document,clipboard,session,structure,layout,query}.rs`，新增 `crates/canvas/tests/semantic_canvas.rs`。与旧格式并存地增加版本 2 文档、五种节点和视图补丁，布局接受外部传入的投影线；视口迁至本地项目状态。 | `cargo test -p canvas --test semantic_canvas`。 |
| 3A 项目会话、快照与事务 | 难；2B、2C、2F | `Cargo.lock`、`crates/app/Cargo.toml`、`crates/app/src/{app,contracts,runtime,project,project_checks,project_library,project_overview,watcher,documents,operations,save,canvas_slot,text_search}.rs`、`crates/app/src/adapters/{project_clone,project_export}.rs`，新增 `crates/app/src/{semantic,project_transaction}.rs`、`crates/app/tests/semantic_transactions.rs`。创建规范清单，按 ID 登记和恢复项目，处理副本与重新定位。管理本地状态、封面回退、快照、事务、撤销栈与 watcher 回声抑制。参考 Z6、Z7、Z8。 | `cargo test -p app --test semantic_transactions`：副本身份与租约、清单字段修订、外部编辑、事件版本和日志重放。 |
| 3B 版本历史与回收站 | 难；3A | `crates/app/src/{app,contracts}.rs`，新增 `crates/app/src/{project_history,project_trash}.rs`、`crates/app/tests/semantic_history.rs`。决策 10 的四种自动触发、手动检查点、历史、恢复、回收站入站与清除。 | `cargo test -p app --test semantic_history`：四种自动触发只提交脏工作树、空闲计时及级联只检查一次、清单封面与 HEAD 引用保护、到期、手动清空、恢复时从回收站取回媒体。 |
| 3C 生成接线 | 难；3B、2D、2E | `crates/app/src/{contracts,canvas_run,media_generation,tasks,asset_library,platform_entry}.rs`、`crates/app/src/adapters/{media_checkpoint,media_provider_plugin,task_checkpoint_sink}.rs`，新增 `crates/app/tests/semantic_generation.rs`。媒体事实收集、编译、报价、两种级联、候选和采纳、按项目 ID 验证任务记录。 | `cargo test -p app --test semantic_generation`：假 provider、take 归属、两种级联、候选入站时机、不重复提交。 |
| 3D Agent 接线 | 难；3C | `crates/app/src/{adapters,agent_queries,contracts}.rs`、`crates/app/src/adapters/{execution_host,tool_provider,canvas_tools,session_store,attachment_store}.rs`，新增 `crates/app/src/adapters/semantic_tools.rs`；`crates/agent/src/{contracts,turn,context,attachments,execution,patch}.rs`；新增 `crates/app/tests/semantic_agent.rs`。 | `cargo test -p app --test semantic_agent`：原字节保持、修订冲突、受保护路径与清单字段、回合撤销、项目描述上下文、数据卡和工具返回；回放录制的跨文件编辑（新增节点并引用实体、复制节点、手改根 ID 后修复引用），核对同回合诊断。 |
| 4A 工作区外壳、库与实体 Inspector | 难；3A | `crates/ui/src/workspace.rs`、`crates/ui/src/workspace/{workspace,file_tree}.rs`、`crates/ui/src/home/{home,new_project,projects}.rs`、`crates/ui/src/state/app_state.rs`、`crates/ui/src/shell/{root,menu_and_window,command_palette}.rs`，新增 `crates/ui/src/workspace/{semantic_library,semantic_inspector}.rs`、`crates/ui/tests/semantic_workspace.rs`。`crates/ui/locales/{workspace,home,projects,file_tree}.yml`。创建表单、首页封面与描述、重复 ID 操作、本地界面状态、固定基础变体页签、名称及别名编辑和文件树的 ID 路径。参考 Z9、Z10。 | `cargo test -p ui --test semantic_workspace`：项目创建预设与验证、首页封面回退、页签宽度记忆、960×700 折叠、键盘路径。 |
| 4B 引用编辑器 | 难；3D | `library/rich-text/src/{contracts,editor,document}.rs`、`crates/ui/src/{design,document}.rs`、`crates/ui/src/document/panel.rs`、`crates/ui/src/agent/{composer,transcript}.rs`、`docs/design/COMPONENTS.md`、`crates/ui/locales/{document,agent,agent_transcript}.yml`，新增 `crates/ui/src/design/mention_picker.rs`、`crates/ui/locales/semantic_diagnostics.yml`（全部 `project_model.*` 诊断文案）、`crates/ui/tests/semantic_mentions.rs`。共用原子源码装饰、名称优先补全、源文切换、剪贴板与查找替换、无障碍标签和聊天记录只读呈现。参考 Z1、Z2。 | `cargo test -p ui --test semantic_mentions` 和 `cargo test -p rich-text`：键盘导航与原子删除、部分选择、IME、剪贴板往返、查找替换保护、源码切换、无障碍名称及每键渲染预算。 |
| 4C 画布与生成卡 | 难；4A、4B、3C | `crates/ui/src/canvas.rs`、`crates/ui/src/canvas/{panel,projection,nodes,node_card}.rs`、`crates/ui/src/canvas/nodes/{basic,generation,media_nodes,scene_nodes,truman_map}.rs`、`crates/ui/src/workspace/semantic_inspector.rs`（生成节点表单）、`crates/ui/locales/{canvas,canvas_nodes,scene}.yml`，新增 `crates/ui/src/canvas/nodes/semantic.rs`、`crates/ui/tests/semantic_canvas.rs`。 | `cargo test -p ui --test semantic_canvas`：投影线、角色选择、跨项目引用卡拒绝、重复挂载、状态徽标、候选条、运行栏和 image-gen Inspector 场景工具。 |
| 4D 版本历史与回收站界面 | 简单；4A、3B | `crates/ui/src/workspace.rs`、`crates/ui/src/workspace/workspace.rs`，新增 `crates/ui/src/workspace/{project_history,project_trash}.rs`、`crates/ui/locales/project_history.yml`、`crates/ui/tests/semantic_history_ui.rs`。历史默认折叠连续的自动检查点。与 4C 文件不重叠，可并行。 | `cargo test -p ui --test semantic_history_ui`。 |
| 4E 界面快照 | 简单；4C、4D、4F | `crates/ui/examples/ui_snapshot.rs`。各界面任务自带本地化键：每个任务只改上面列出的 `crates/ui/locales/*.yml`，合并时 `i18n` 测试即通过；旧文案键从 `resources/i18n/` 查找。 | `cargo test -p ui --test style_hygiene --test i18n`；按 UI 指南生成工作区、B2、Inspector、库、版本历史和回收站的快照。 |
| 4F 旧项目 AI 迁移指南 | 难；3B、3D、4A | 新增 `resources/skills/project-migration/SKILL.md`、`crates/app/tests/project_migration.rs` 与 `crates/app/tests/fixtures/project_migration/`；修改 `crates/app/src/{project,project_checks,project_library,contracts}.rs`、`crates/app/src/adapters/{execution_host,tool_provider}.rs`、`crates/ui/src/home/{home,new_project,projects}.rs` 及 `crates/ui/locales/{home,projects}.yml`。接线旧格式错误对话框、Agent 授权和迁移结果确认，复用导入与采纳事务。 | `cargo test -p app --test project_migration`：回放迁移，校验新项目诊断、媒体和 Git 检查点，断言旧目录全树零写入。 |
| 5A 切换与删除 | 难；全部（含 4F） | 启用新格式，删除下节所列旧路径及原地打开用例。按决策 2 改写 `crates/AGENTS.md` 的 Data compatibility 和 Required coverage、`docs/migration/AGENTS.md` 及其链接的模块兼容与验收规则：拒绝原地打开旧项目，采用内置指南的只读 AI 迁移。 | `cargo test --workspace`；旧项目拒绝打开时零写入，指南录制用例通过。 |

每个任务都运行仓库规定的 `cargo fmt --check`、`cargo clippy --workspace --all-targets --all-features -- --deny warnings` 和相应测试，5A 最后运行 `cargo test --workspace`。构建前检查磁盘空间，验证后按工作区规则清理构建输出。

### 切换时删除的旧路径

- `crates/canvas/src/document.rs` 中无版本标记的旧格式接收和宽容解析 `parse_legacy_json`；`session.rs` 的局部撤销、重做栈；`structure.rs` 写入的 `canvasGroup` 类型；`clipboard.rs` 中 `referenceOrder`、`promptModel`、`mediaTask` 的改写和节点资产目录搬运；画布连线的存储、`Connect` 类命令和连线查询；按 JavaScript 数值兼容的序列化规则。
- 画布节点类型 `remote-textNode`（文本和生成两用）、`remote-llmNode`、`remote-imageGenerationNode`、`remote-videoGenerationNode`、`remote-audioGenerationNode`、`remote-imageNode`、`remote-videoNode`、`remote-audioNode`，以及 `crates/ui/src/canvas/nodes.rs` 中按字符串猜类型的 `classify_node`。`remote-frameAnalysisNode` 不再是画布节点，镜头分析保留在媒体工具中。`remote-trumanMap` 换成 `trumanmap` 节点和 `scenes/` 路径。
- `crates/app/src/canvas_run.rs` 中的 `text_request`、`media_request`、`pending_media_task`、按画布打开时恢复的 `resume_pending_node_tasks`，以及根据端口值反推生成输入的分支。`platform_entry.rs`、`asset_library.rs`、`agent_queries.rs` 中创建、解析或注入画布节点 `textSnapshot`、`textPath`、`outputs` 和节点私有 `assets/<node-id>/` 的代码。
- `crates/app/src/media_generation.rs` 和 `adapters/media_provider_plugin.rs` 中的全局 `MEDIA_TASKS_V2_DIR`、`legacy_task_paths`、`adapt_legacy_v1_record`、`extract_legacy_provider_and_model`；`adapters/media_checkpoint.rs` 中旧 blob 的恢复路径。`crates/app/src/save.rs` 中按画布的 `undo`、`redo`。旧项目会话文件的只读回落。
- 草稿、提升、跨项目草稿降级、草稿引用诊断和 `PromoteDraft` 不进入新 schema。画布 `ref` 不保存 `cachedPath`、`rootKind`。
