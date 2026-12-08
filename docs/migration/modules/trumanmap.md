# `trumanmap`

> 优先级：P4（轨道 E，独立立项）　负责 agent：未分配　类型：业务 crate　位置：`crates/trumanmap/`

## 职责

"白模预演 TrumanMap"：在三维白模场景里搭景、安排人物走位与对白、自动分镜运镜，并导出预演小样、镜头表和分镜图。基于 Bevy，按轨道 E 验证和交付。开发原型独立构建和运行。正式功能由 Openflow 主应用启动并监督，主线切换时是否允许暂缺见待定问题。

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
| `apps/web/src/pages/home/pages/trumanMap/index.vue`、`sceneProject.vue` | `createScene`、`renameScene`、`generate`、`projectPath` | 普通画布格式的 `白模预演.json`，保留 ID、旧场景节点与目录登记；描述作为编辑器 AI 的首条消息 | Vue 和插件 HTTP 入口 |
| `packages/nodes/trumanMap/src/sceneDocument.ts`、`sceneValidation.ts` | `createSceneDocument`、`parseSceneDocument` | 旧场景类型、校验、默认值及兼容样本 | 浏览器运行时 |
| `packages/nodes/trumanMap/src/exportBundle.ts`、`exportRender.ts`、`cameraDocument.ts` | `exportItemKeys`、`captureOverview`、`renderProgramVideos`、`previsFps`、`getFilmSize` | 导出项、分镜顺序、成片画幅与 24 fps 预演 | 浏览器 Canvas 与编码器 |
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
| 伴随程序监督 | `tokio`（`process`、`io-util`、`sync`、`time`）、`futures-core`、`uuid`（v4） | 有界管道、异步进程监督与会话标识，复用锁版本 |
| 视频 | 通过端口，不直接依赖 | |

## 设计

### 进程与窗口

基线采用随 Openflow 安装的 `trumanmap-studio` 伴随程序，由主应用按安装目录内的固定路径启动并监督。伴随程序拥有单独的 Bevy 原生窗口，始终在其进程主线程运行 Bevy 事件循环，GPUI 进程保持自己的主循环。每次最多一个活动编辑器。对同一场景再次打开时激活现有窗口；打开不同场景先完成原会话保存或确认放弃。伴随程序只从主应用请求业务操作；权威状态、项目租约、用户文件、模型密钥、生成和编码服务均在主应用。此装配属于桌面应用的受监督工具，不监听网络，不独立发行。独立窗口方案的所有者决策和三平台 T1 验证是交付前置。[Bevy 窗口事件循环](https://docs.rs/bevy/latest/bevy/winit/struct.WinitPlugin.html)

`Studio::run` 从交给它的固定、已验证安装路径启动进程，工作目录不指向项目，清除继承环境并仅传递 Bevy/winit 启动必需的平台窗口、桌面和本地化变量；日志不经过协议流。父进程保留子进程句柄和两根私有继承管道（子 stdin/stdout）；stderr 独立、有界采集，日志仅记录归类后的事件及错误码。父端以继承 stdin 发送首条 `Open` 头（主协议版本与会话随机 nonce），子进程回传带相同字段的 `Hello`。父端核对后发送场景正文，10 秒内收到 `Ready` 后才向 UI 返回打开成功。版本、超时、畸形帧或早退出均结束会话并等待回收子进程，返回 `trumanmap.studio_unavailable` 或 `trumanmap.invalid_protocol`。正常关闭先请求 Bevy 窗口结束并取得保存或放弃决策；保存失败不关闭。主应用强制退出时，等待保存收尾至多 5 秒，随后终止并回收子进程；不得把未确认写入标为已保存。子端读到父端管道关闭后退出。

#### 私有管道协议

每条消息是小端 `u32` 长度、单字节记录类型、载荷。长度包含类型字节，拒绝长度为零、未知类型、无效状态转移与超限数据，分配前核对长度。类型 1 为 UTF-8 JSON 头，最大 64 KiB，字段为 `version`、`session`、`messageId`、`replyTo`（回复时）、`operation`、`body`；类型 2 为二进制块，载荷含小端 `u64` 传输 ID、`u64` 字节偏移及至多 1 MiB 的内容。开始传输时声明用途、传输 ID 与总长度；接收端按顺序校验偏移与总长，使用单块确认施加背压。场景正文最多 32 MiB，单素材最多 100 MiB；不在 JSON 中内联二进制。视频帧逐帧消费，不一次积存；等待队列每方向最多 8 条控制请求及 1 个未确认数据块。生命周期和取消信号不被较大数据块阻塞。

父到子的命令为 `Open`、`Focus`、`Save`、`Export`、`Close`、`Cancel`、`Asset`、`AssistantEvent`，子到父为 `Hello`、`Ready`、`Modified`、`SaveDocument`、`GetAsset`、`AssistantRequest`、`ExportFrame`、`ExportArtifact`、`ExportProgress`、`Closed` 与 `Error`。父子都用 `replyTo` 关联应答和错误，拒绝重复终态或跨会话记录；限流采用有界队列与编号应答，无连接重试或自动重放。并发序号与会话号在运行期有效，关闭后清除。

父端只接受本会话已登记的素材标识，通过 `SceneStorage` 校验工作区根、场景归属、相对路径和修订。子进程收发素材字节和逻辑 ID，无主应用选择的目录或任意读写路径。glTF 只从本会话提供的虚拟素材资源读取，拒绝未登记的外部 URI。进程隔离用于事件循环与故障边界；对文件权限的可验证约束是宿主端口与协议拒绝越权。

### 场景文件

沿用 `assets/<节点ID>/scene.json`，保留旧的 `trumanMapPath`、复制快照 `trumanMapSnapshot`、`trumanMapRecovery` 及未知字段。路径读写经 `workspace` 校验，无法打开的旧引用仍留在节点数据里并报告错误。无编辑的场景保留原字节，编辑后保留未知字段。撤销用独立的场景命令栈。

防抖 500 ms，并为每个场景串行提交，捕获原工作区和节点身份。通过 `SceneStorage` 先写已验证的素材，再原子提交场景。只有场景写入成功后，`app` 才提交更新画布引用和清除对应复制快照的画布命令。场景失败时保留原引用和未保存编辑，画布失败时保留已写场景与旧画布或快照并开放重试。重试先核对项目、节点、场景与画布当前修订。编辑器可随保存提供不超过 512 KiB 的 320 × 180 PNG 封面；保存成功后由宿主经 `workspace` 写入 `assets/<节点ID>/truman-cover.png`。封面错误不使场景保存失败，保留上一张有效图；无封面时显示图标。读取封面走已有授权图片源，无需启动伴随程序。

首页使用已有 `workspace::ProjectRegistry` 的场景登记，只有可解析的 `白模预演.json` 可以登记为预演项目。新建在确认空目录后用独占写创建该画布，保留 `openflowCanvas: true`、初始视口和唯一旧类型 `remote-trumanMap` 节点；发现同名已有文件则按旧画布格式校验并打开，永不覆盖。新场景通过编辑器握手后再把描述、画幅、时长和最多四张已校验参考图作为首条 AI 布景请求交付；打开失败或取消保留已成功创建的文件，允许重开，不自动重发生成。改名仅改登记显示名；移除仅取消登记，原文件保留。

### 世界模拟

人物沿路径移动，锚点带到达时间、速度、停靠；动作来自动画库（重定向到统一骨架）；对白按时间轴触发。群体避让用 `dodgy_2d`，路径用导航网格。模拟必须是确定性的：同一场景同一时间点得到同一结果，导出镜头与预览一致。

### 导演

按规则从场景与对白生成镜头序列：机位、景别、焦段、运镜；输出为时间轴上的镜头对象，可手动调整。

### 导出

捕获编辑器当前场景快照及目标画布身份，导出时保留顺序和时间戳。预演视频以 24 fps 逐帧读取，经 `app` 的 `VideoExporter` 服务编码。720p 和 1080p 档的长边分别是 1280、1920，短边从场景画幅计算，按旧版 `getFilmSize` 四舍五入到偶数；包括 720 × 1280 的竖屏、1280 × 536 的宽银幕和 1920 × 1440 的 4:3。每个独立制品从帧号 0 起连续递增，单帧 RGBA8；只有生产方显式成功结束，流才返回正常 EOF。异常断开和取消要求编码端终止并清理。分镜、镜头表、选中片段和导出包沿旧版导出项，按用户选择送回画布、素材库或明确选定的导出位置。子进程返回字节或通过有界帧流生产数据，父端经 `workspace` 私有暂存并在完整验证后发布。取消清理本次暂存，中途不会提交半成品节点。画布目标切换、被删除或修订失配时停止画布提交，既有数据不变；需重试时由用户启动新操作。

## 契约（Contracts）

### 对外提供

```rust
pub struct SceneDocument { }
impl SceneDocument {
    pub fn parse(bytes: &[u8]) -> Result<Self, SceneError>;
    pub fn to_bytes(&self) -> Result<Vec<u8>, SceneError>;
    pub fn empty() -> Self;
}

pub struct StudioConfig { }
impl StudioConfig {
    pub fn new(executable: std::path::PathBuf, locale: String) -> Self;
}

pub struct StudioServices { }
impl StudioServices {
    pub fn new(
        storage: std::sync::Arc<dyn SceneStorage>,
        assistant: std::sync::Arc<dyn AssistantPort>,
        video: std::sync::Arc<dyn VideoExporter>,
    ) -> Self;
}

pub struct Studio { }
impl Studio {
    pub async fn run(config: StudioConfig, services: StudioServices, document: SceneDocument) -> Result<StudioHandle, StudioError>;
}

pub type StudioEvents = StudioStream<StudioEvent>;

pub struct StudioHandle { }
impl StudioHandle {
    pub fn take_events(&mut self) -> Option<StudioEvents>;
    pub async fn focus(&self) -> Result<(), StudioError>;
    pub async fn request_save(&self) -> Result<(), StudioError>;
    pub async fn close(&self) -> Result<(), StudioError>;
    pub fn export(&self, request: ExportRequest, cancel: CancellationToken) -> (TaskId, StudioStream<TaskEvent<ExportOutput>>);
}

#[non_exhaustive]
pub enum StudioEvent { Saved, SaveFailed(StudioError), Modified, Closed, Failed(StudioError) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution { Hd720, FullHd1080 }

#[non_exhaustive]
pub enum ExportRequest { Preview { resolution: Resolution }, ShotList, Storyboard, Bundle(ExportPicks) }

#[derive(Clone, Debug, Default)]
pub struct ExportPicks { }
impl ExportPicks {
    pub fn with_item(self, item: ExportItem, included: bool) -> Self;
    pub fn includes(&self, item: ExportItem) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportItem { Overview, Frames, Views, Clips, Script, Previs, ShotList, Edl }
```

`take_events` 仅能取得一次接收端。保存和关闭等待子端应答；关闭时用户取消返回 `trumanmap.cancelled` 并保留会话。`ExportPicks::default` 使用旧版的默认选中项。导出流只发送一个终态，进度可合并，缓存的编辑器画面跨命令复用。非交互的验证和编码由后台运行，GPUI 只处理业务快照与状态。

### 需要的端口

端口未来值和流沿用稳定任务与取消语义，均可跨线程调用：

```rust
pub type StudioFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, StudioError>> + Send + 'a>>;
pub type StudioStream<T> = std::pin::Pin<Box<dyn futures_core::Stream<Item = T> + Send>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StudioAssetId { }
impl StudioAssetId {
    pub fn new(id: u64) -> Self;
    pub fn as_u64(&self) -> u64;
}

pub struct SceneSaveBatch { }
impl SceneSaveBatch {
    pub fn document(&self) -> &[u8];
    pub fn assets(&self) -> &[(StudioAssetId, Vec<u8>)];
    pub fn cover_png(&self) -> Option<&[u8]>;
}

pub struct VideoExportRequest { }
impl VideoExportRequest {
    pub fn resolution(&self) -> Resolution;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn frames_per_second(&self) -> u32;
}

pub struct VideoFrame { }
impl VideoFrame {
    pub fn index(&self) -> u64;
    pub fn rgba8(&self) -> &[u8];
    pub fn shared_rgba8(&self) -> std::sync::Arc<[u8]>;
}

pub trait SceneStorage: Send + Sync {
    fn load_asset(&self, asset: StudioAssetId, cancel: CancellationToken) -> StudioFuture<'_, Vec<u8>>;
    fn save(&self, batch: SceneSaveBatch, cancel: CancellationToken) -> StudioFuture<'_, ()>;
}

pub trait AssistantPort: Send + Sync {
    fn send(&self, request: AssistantRequest, cancel: CancellationToken) -> StudioStream<AssistantEvent>;
}

pub trait VideoExporter: Send + Sync {
    fn encode(&self, request: VideoExportRequest, frames: StudioStream<VideoFrame>, cancel: CancellationToken)
        -> StudioFuture<'_, ExportOutput>;
}
```

`SceneSaveBatch` 只含当前场景文档字节、需要发布的本会话已分配素材槽及可选封面；目标工作区、节点和期望修订由宿主会话持有。`VideoFrame` 为带帧号的紧密 RGBA8，分辨率由 `VideoExportRequest` 指定。`shared_rgba8` 克隆同一像素分配。编码适配见 [media M4](../tasks/media.md#m4-白模预演视频编码)。`ExportOutput` 的制品存放由父端暂存服务管理，子端既不选择文件名和路径，也不返回可直接使用的绝对路径。

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `SceneStorage` | `app`（经 `workspace`、`canvas`） | 读取场景和模型，按素材 → 场景 → 画布引用提交保存。测试替身记录顺序并可注入每一步失败 |
| `AssistantPort` | `app`（经 `agent`） | AI 布景与对话：发送请求、接收事件、回传工具结果 |
| `VideoExporter` | `app`（经 `media`） | 把渲染的帧序列编码为 MP4 |

### 事件与错误

`StudioError`（稳定码）：`trumanmap.invalid_scene`、`trumanmap.unsupported_version`、`trumanmap.gpu_unavailable`、`trumanmap.asset_missing`、`trumanmap.save_failed`（保留未完成的保存状态，返回失败环节）、`trumanmap.export_failed`、`trumanmap.cancelled`、`trumanmap.studio_unavailable`（进程启动、异常退出或未应答）、`trumanmap.invalid_protocol`（版本失配、畸形或跨会话消息）。导出是长任务，使用 `TaskEvent`。

### 数据格式

- **场景**：`assets/<节点ID>/scene.json`，旧格式；读后写回未改部分字节级不变，未知字段保留。
- **动画数据**：压缩格式（`animationDataCompaction.ts` 定义），读取兼容。
- **导出**：MP4（720p、1080p）、镜头表网页（含每镜截图）、分镜图（PNG）。

### 并发与线程

Bevy 始终在其子进程主线程运行。父端和子端都在后台读写有界管道，通过消息传递唤醒窗口；关闭、取消和故障的业务终态由父端统一发出。

### 稳定性

场景文件版本字段升级只做向前兼容；端口为 `#[non_exhaustive]`。

## 对其他模块的要求

- `app` 负责启动、保存、AI 与导出的端口适配，并在节点封面需要时请求缩略图。装配见 [U16](../tasks/app.md#u16-白模预演会话与画布装配)。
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
- 在 macOS、Windows、Linux 分别由主应用启动开发或安装路径中的伴随程序，核对启动超时、关闭/焦点切换、主窗口持续响应、解码失败、子进程异常退出、父进程关闭后子进程回收及用户数据保留。见 [TrumanMap 施工单](../tasks/trumanmap.md)。

## 待定问题

- **主线切换时是否允许暂缺**（仅所有者可决定）：建议允许，轨道 E 独立排期；原生版显示"暂不可用"并保留场景文件。
- **窗口方案**（所有者问题，影响 UI-25b 的交付）：建议确认随应用打包的受监督 Bevy 伴随程序，三平台 T1 实测通过后进入产品装配。若必须与 GPUI 同进程，则先在三平台验证双事件循环和故障回收，再更新契约与施工单。
- **Bevy 版本与生态**：独立验证 Bevy 与导航、避让 crate 的版本匹配、三平台构建及运行。若集成到 GPUI 窗口，再验证渲染器间交接。
- **旧场景的所有字段**：用真实场景整理格式说明（体量大）。
- **AI 布景的建模引擎**：旧版首次使用需联网下载建模引擎，并依赖 Node.js；原生版必须去掉对 Node.js 的依赖，由所有者确认。建议先用 Rust 实现旧版工具集中已定的程序化建模与摆放，避免把 T3 绑定到插件运行时；若选择 Wasm 插件，先冻结模型工具的来源、许可与宿主契约。
