# `trumanmap`

> 优先级：P4（轨道 E，独立立项）　负责 agent：未分配　类型：业务 crate　位置：`crates/trumanmap/`

## 职责

"白模预演 TrumanMap"：在三维白模场景里搭景、安排人物走位与对白、自动分镜运镜，并导出预演小样、镜头表和分镜图。基于 Bevy，按轨道 E 验证和交付。开发原型独立构建和运行。正式功能属于 Openflow 桌面应用，主线切换时是否允许暂缺见待定问题。

- **场景模型**：场景文件（地形、建筑、家具、人物、灯光、路径、对白、时间轴、镜头）的数据结构与读写。
- **世界模拟**：人物走位与动作、对白时序、群体避让、世界光照（日戏、黄昏、夜戏、阴天、雨夜）。
- **导演**：自动分镜（机位、景别、焦段、运镜）与按对白分镜。
- **AI 布景**：调用 Agent 与模型搭建场景，建模工具；每次最多 4 张参考图。
- **素材库**：程序化白模素材（建筑、家具、人物）、动画库。
- **导出**：预演小样（MP4，720p 或 1080p）、镜头表（带截图的网页，可另存 PDF）、分镜图到画布。
- **编辑器**：对象拖动与框选、旋转、复制、撤销与重做、相机漫游（滚轮朝鼠标推进、右键环视、WASD）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。`packages/nodes/trumanMap/` 约 2.3 MB 源码，是体量最大的单个模块，读源码时按下表的入口进入。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `packages/nodes/trumanMap/src/index.vue` | `sceneFilePath`、`writeSceneText`、`flushSceneWrite`、`loadScene` | 先保存场景再更新画布引用，旧路径、复制快照、恢复字段、500 ms 防抖与写入排序 | Vue 和宿主 HTTP 错误形状 |
| `packages/nodes/trumanMap/readme.md` | 功能与操作说明、许可证（Holodeck 派生部分 MIT，其 examples 数据 CC0；Quaternius Universal Animation Library CC0；fzstd MIT）；场景保存在工作区 `assets/<节点ID>/scene.json`，生成的模型也在该目录 | **许可证与归属声明必须随包保留**；场景与模型的保存位置与格式；操作手感 | 联网下载建模引擎与 Node.js 22.2 依赖 |
| `packages/nodes/trumanMap/src/sceneStudio.vue`、`sceneViewport.ts`、`worldLife.ts`、`stageDirector.ts`、`holodeckAgent.ts`、`setTemplates.ts`、`performanceTimeline.vue` | 编辑器主体、视口、世界生命（人物与群体）、导演、AI 布景代理、影视景模板、表演时间轴 | 场景模型字段、导演规则（景别、焦段、运镜）、模板数据、表演时间轴语义 | Vue 与 three.js 渲染代码 |
| `.../src/ai*.ts`（`aiScene.ts`、`aiTerrain.ts`、`aiPlacement.ts`、`aiModelParts.ts`）、`agentConversation*`、`agentHost.ts`、`agentSessions.ts` | AI 布景：场景生成、地形、摆放、模型部件；节点内置的 Agent 对话界面与会话 | AI 的工具集合与参数（地形、摆放、建模）；会话沿用 `agent` 的会话格式 | 节点内自带的对话 UI（改用 `ui` 的 Agent 对话组件） |
| `.../src/architecture*.ts`、`asset*.ts` | 建筑目录（民用、花园、工业、结构）、素材目录、元数据、预览 | 程序化素材定义（原创程序化几何）、素材元数据与语言文件 | 无 |
| `.../animationDataCompaction.ts`、`nodeCompression.ts`、`extractI18n.ts` | 动画数据压缩、节点压缩（fzstd）、文案抽取 | 压缩后的动画数据的格式（旧场景引用） | 抽取脚本 |
| `packages/tools/trumanMap/` | Agent 工具：建模工具、场景操作工具 | 工具名称与参数 | 工具作为 TS 插件的形态 |
| `apps/web/src/pages/home/pages/trumanMap/` | 首页入口页面 | 无 | 属于 `ui` |
| `patches/` | 与 TrumanMap 无关 | — | — |

## 边界（不做什么）

- **桌面集成**：`ui` 负责 Openflow 界面入口与宿主窗口，`app` 协调编辑器会话与业务操作。`trumanmap` 提供场景、编辑操作和 Bevy 渲染。
- **不直接调用模型**：AI 布景通过端口调用 `agent`（由 `app` 适配）；导出视频通过端口调用 `media`；落盘通过 `workspace`。
- **不做主画布节点逻辑**：节点在画布上的缩略与封面由 `ui` 与 `canvas` 处理；本模块只提供场景与渲染。
- 不依赖其他业务 crate（规则 1）；Bevy 渲染由本 crate 自带，不依赖 GPUI。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 引擎 | `bevy`（锁定版本） | ECS、渲染、glTF 加载、动画；与 `MIGRATION_PLAN.md` §3 一致 |
| 路径与导航 | `rerecast` + `polyanya` / `vleue_navigator`；群体避让 `dodgy_2d` | 开源核查表已列；需验证 Bevy 版本匹配 |
| 序列化 | `serde`、`serde_json`、`zstd`（压缩） | 场景文件 |
| 数学 | `glam`（Bevy 自带） | |
| 视频 | 通过端口，不直接依赖 | |

## 设计

### 进程与窗口

开发阶段用 Bevy 原型的独立窗口验证事件循环、glTF、寻路与避让。用相同场景对比导航生成、路径质量和帧时间，并在三平台验证窗口入口。原型通过后，再确定 Openflow 的窗口装配及事件循环、资源生命周期和故障处理方式。正式版通过主应用入口启动该功能。

### 场景文件

沿用 `assets/<节点ID>/scene.json`，保留旧的 `trumanMapPath`、复制快照 `trumanMapSnapshot`、`trumanMapRecovery` 及未知字段。路径读写经 `workspace` 校验，无法打开的旧引用仍留在节点数据里并报告错误。无编辑的场景保留原字节，编辑后保留未知字段。撤销用独立的场景命令栈。

防抖 500 ms，并为每个场景串行提交，捕获原工作区和节点身份。通过 `SceneStorage` 先写已验证的素材，再原子提交场景。只有场景写入成功后，`app` 才提交更新画布引用和清除对应复制快照的画布命令。场景失败时保留原引用和未保存编辑，画布失败时保留已写场景与旧画布或快照并开放重试。重试先核对项目、节点、场景与画布当前修订。

### 世界模拟

人物沿路径移动，锚点带到达时间、速度、停靠；动作来自动画库（重定向到统一骨架）；对白按时间轴触发。群体避让用 `dodgy_2d`，路径用导航网格。模拟必须是确定性的：同一场景同一时间点得到同一结果，导出镜头与预览一致。

### 导演

按规则从场景与对白生成镜头序列：机位、景别、焦段、运镜；输出为时间轴上的镜头对象，可手动调整。

## 契约（Contracts）

### 对外提供

```rust
pub struct SceneDocument { }
impl SceneDocument {
    pub fn parse(bytes: &[u8]) -> Result<Self, SceneError>;
    pub fn to_bytes(&self) -> Result<Vec<u8>, SceneError>;
    pub fn empty() -> Self;
}

pub struct Studio { }
impl Studio {
    pub fn run(config: StudioConfig, services: StudioServices, document: SceneDocument) -> Result<StudioHandle, StudioError>;
}

pub struct StudioHandle { }
impl StudioHandle {
    pub fn events(&self) -> StudioEvents;
    pub fn request_save(&self);
    pub fn close(self);
    pub fn export(&self, request: ExportRequest, cancel: CancellationToken) -> (TaskId, impl Stream<Item = TaskEvent<ExportOutput>>);
}

#[non_exhaustive]
pub enum StudioEvent { Saved, SaveFailed(StudioError), Modified, Closed, AssistantRequest(AssistantRequest) }

pub enum ExportRequest { Preview { resolution: Resolution }, ShotList, Storyboard }
```

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `SceneStorage` | `app`（经 `workspace`、`canvas`） | 读取场景和模型，按素材 → 场景 → 画布引用提交保存。测试替身记录顺序并可注入每一步失败 |
| `AssistantPort` | `app`（经 `agent`） | AI 布景与对话：发送请求、接收事件、回传工具结果 |
| `VideoExporter` | `app`（经 `media`） | 把渲染的帧序列编码为 MP4 |

### 事件与错误

`StudioError`（稳定码）：`trumanmap.invalid_scene`、`trumanmap.unsupported_version`、`trumanmap.gpu_unavailable`、`trumanmap.asset_missing`、`trumanmap.save_failed`（保留未完成的保存状态，返回失败环节）、`trumanmap.export_failed`、`trumanmap.cancelled`。导出是长任务，使用 `TaskEvent`。

### 数据格式

- **场景**：`assets/<节点ID>/scene.json`，旧格式；读后写回未改部分字节级不变，未知字段保留。
- **动画数据**：压缩格式（`animationDataCompaction.ts` 定义），读取兼容。
- **导出**：MP4（720p、1080p）、镜头表网页（含每镜截图）、分镜图（PNG）。

### 并发与线程

Bevy 窗口在对应平台要求的线程运行，独立原型拥有自己的主循环。与宿主通过有界通道交换事件，保存和导出在后台任务。

### 稳定性

场景文件版本字段升级只做向前兼容；端口为 `#[non_exhaustive]`。

## 对其他模块的要求

- `app` 负责启动、保存、AI 与导出的端口适配，并在节点封面需要时请求缩略图。
- `ui` 负责宿主窗口入口和主画布上的 TrumanMap 节点视图，通过 `app` 调用编辑器操作。
- 日志：场景大小、对象数、模拟步数、导出帧数、耗时；不记录对白与剧本内容。

## 验收与测试

验收项如下。运行 `cargo test -p trumanmap`，渲染用无窗口的离屏模式或软件适配器：

- **场景往返**：`tests/fixtures/` 中 master 的真实场景（脱敏）读后写回，未改动部分不变，未知字段保留。
- **引用与保存**：验证旧引用和复制快照、缺件留存、素材 / 场景 / 引用写入顺序、两次写入之间退出后的重试，以及切项目时完成的保存仍指向原工作区。缺少 Bevy 编辑器的发行版也能保留旧画布和场景文件。
- **模拟确定性**：固定场景在固定时间点的人物位置与动作帧与参考一致（容差内）。
- **导演**：固定对白与场景生成的镜头序列快照。
- **撤销**：编辑命令的撤销与重做。
- **导出**：小场景导出视频、镜头表、分镜图；取消；`VideoExporter` 用假实现。
- **AI 端口**：用脚本化的假 `AssistantPort` 测试工具调用（地形、摆放、建模）的应用结果。
- **许可证**：包内含 Holodeck、Quaternius、fzstd 的许可证与归属文本（测试检查文件存在）。
- **性能**：中等场景的帧率与内存，对照 `MIGRATION_PLAN.md` §1。
- 在三个平台上启动并打开样例场景（需要环境，标记）。

## 待定问题

- **主线切换时是否允许暂缺**（仅所有者可决定）：建议允许，轨道 E 独立排期；原生版显示"暂不可用"并保留场景文件。
- **窗口方案**（阶段 0，项目所有者确认）：建议先验证 Openflow 内的独立窗口。若事件循环或渲染集成不满足要求，再评估同窗口嵌入或由主应用监督的子进程。各方案按三平台的窗口生命周期、资源占用及故障恢复结果取舍。
- **Bevy 版本与生态**：独立验证 Bevy 与导航、避让 crate 的版本匹配、三平台构建及运行。若集成到 GPUI 窗口，再验证渲染器间交接。
- **旧场景的所有字段**：用真实场景整理格式说明（体量大）。
- **AI 布景的建模引擎**：旧版首次使用需联网下载建模引擎，并依赖 Node.js；原生版必须去掉对 Node.js 的依赖，选项：用 Rust 实现建模工具，或转为 Wasm 插件。
- **导出视频的编码路径**：帧序列经 `media` 编码，还是 Bevy 自带的视频抓取。
