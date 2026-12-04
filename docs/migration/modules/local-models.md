# `local-models`

> 状态：契约草案　优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/local-models/`

## 职责

在用户电脑上运行的 AI 模型：模型清单与下载、推理会话、各类任务的前后处理。**进程内运行**，不起子进程、不起本地服务。

- **模型目录**：模型 ID、名称、版本、文件名、大小、SHA-256、多来源下载地址、依赖资源。
- **模型文件管理**：下载（多源回退、断点、进度、校验）、安装、删除、状态查询、变更通知。
- **推理运行时**：ONNX（`ort`）会话管理、执行后端选择（CPU、CoreML、DirectML、CUDA）、会话缓存与回收。
- **任务**：图像（抠图、超分、深度估计、法线、轮廓与线稿、擦除修复、人脸与手部检测、人像分割）、视频（补帧、超分、抠像、跟踪）、音频（语音转字幕、降噪、人声分离、对白停顿压缩）。
- 每个任务返回统一的任务事件（进度、取消、结果）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/localModel/catalog.ts` | 模型目录 `modelAssets`：每项 `id`、`name`、`displayName`、`version`、`fileName`、`size`、`sha256`、`sources[]`；已列模型：`teed`、`animeFace`、`palmDetection`、`handPose`、`anime4kFast/Balanced/Quality`、`rife`（4.25 Lite）、`faceDetection`、`personSegmentation`、`realEsrgan`（×4）、`depthAnything`（V2 Small）、`ormbg`、`migan`、`whisper`（Base Q5_1）、`whisperRuntime`（仅 Windows x64）以及 `assets/` 下的抠图法线、语音降噪、视频生产资源 | **全部 ID、文件名、大小、SHA-256 与来源**（用户已下载的文件按 `fileName` 与哈希识别，必须继续有效）；来源回退顺序（Hugging Face、ModelScope、镜像、官方） | `markMessages` 的文案（改为 `ui` 的本地化键） |
| `.../assets/sources.ts`、`mattingNormals.ts`、`speech.ts`、`videoProduction.ts` | 来源构造（`huggingFaceSources`、`modelScopeSource`、`githubSources`）和各类资源定义 | 来源列表与固定修订号（防供应链漂移） | 无 |
| `.../runners.ts`、`onnx/runner.ts`、`onnx/localModelProcess.ts`、`onnx/format.ts` | 推理运行器：`configureModelRunners`、`getDeploymentModelRunner`；ONNX 在**独立进程**里运行（`process.on("message")`），消息协议传输张量，断连即退出 | 运行器选择语义；张量格式处理（`format.ts`）；会话关闭语义 | 独立进程与 IPC（新版进程内，见设计） |
| `apps/server/src/utils/localModel/index.ts`、`apps/server/src/utils/localModel/pluginCatalog.ts`、`apps/server/src/utils/localModel/pluginChanges.ts` | `assetPathFor`、`isInstalled`、`installModel` 与插件模型清单 | `model/` 布局、大小和 SHA-256、插件模型身份和版本隔离 | 旧 JS 运行器的安装依赖 |
| `apps/server/src/utils/localModel/audio/speech.ts`、`apps/server/src/routes/localModels/processAudio.ts` | `processSpeech`、`tighten` 与 `tightenSpeech.pauseMs` 校验 | 200–2500 ms 的停顿阈值、Silero VAD 帧映射、原始立体声片段拼接和无对白错误 | HTTP 壳 |
| `apps/server/src/utils/localModel/audio/whisper.ts`、`audio/deepFilterNet.ts`、`audio/separation.ts` | `transcribeSpeech`、降噪与人声分离 | 字幕时间轴、降噪和分离的分段拼接 | 本地推理命令行包装，媒体解码仍经 `media` |
| `.../image/handPose.ts`、`materialNormals.ts`、`parts.ts`、`upscale.ts` | 手部姿势、材质法线、人脸分区、超分 | 前后处理（缩放、归一化、分块、拼接、阈值） | 无 |
| `.../video/processing.ts` | 视频帧处理流水线 | 帧级流水线与进度 | 无 |
| `apps/server/src/routes/localModels/` | 路由：目录、下载、删除、运行 | 业务行为：下载可取消、安装需校验、删除用户模型需确认 | 路由壳 |
| `packages/nodes/videoNode/src/`（`rifeFrames.ts`、`portraitMatting.ts`、`subtitleRepair.ts`、`videoTracking.ts` 等）、`packages/nodes/imageNode/src/`（`handPose.ts`、`imageInpaint.ts`、`materialNormals.ts`） | **节点侧算法**：前端里直接做的后处理 | 算法本身（与 `ui` 的 Canvas 绑定的部分另算） | 与 Vue 耦合的部分 |

## 边界（不做什么）

- `app` 传入应用数据根，经 `ModelStore` 把模型的暂存、已验证文件的发布和经确认的删除交给 `workspace`。
- **不做界面**：模型管理页、进度条、选择在 `ui`。
- **不做云端推理**（在 `providers`）。
- **不做视频解码编码**（在 `media`）：输入是已解码的帧或样本，输出是帧或样本。`app` 负责连接 `media` 与本模块。
- **不依赖其他业务 crate**。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| ONNX 推理 | `ort`（ONNX Runtime 绑定） | 执行后端按平台启用 |
| 语音识别 | `whisper-rs`（whisper.cpp 绑定） | 进程内；替代旧版 Windows 的可执行文件 |
| 降噪 | DeepFilterNet 官方 Rust 库（`deep_filter`，评估许可证） | 或经 `ort` 运行其 ONNX 导出 |
| 张量 | `ndarray` | 前后处理 |
| 图像 | `image`、`fast_image_resize` | |
| 下载与校验 | `reqwest`、`sha2` | 断点续传、校验 |
| 异步 | `tokio` | |

## 设计

### 进程内推理

旧版为了隔离与可终止性把 ONNX 放在独立进程。新版在进程内运行：

- 后台线程运行推理。每次 ONNX 调用使用独立 `RunOptions` 与 `Session::run_with_options`，取消时从另一线程调用 `RunOptions::terminate`。Whisper 通过 `FullParams::set_abort_callback_safe` 查询任务的取消状态。每段前后仍检查取消，丢弃已取消的输出，后台实际返回后才释放该次推理资源。取消时延以各平台的 CPU 和启用的加速后端实测为准。 [ORT Session](https://docs.rs/ort/latest/ort/session/struct.Session.html) · [Whisper FullParams](https://docs.rs/whisper-rs/latest/whisper_rs/struct.FullParams.html)
- 会话缓存：按（模型 ID、后端）缓存，空闲超时回收；内存超过预算时按最久未用淘汰。
- 崩溃隔离：推理库崩溃会带走应用。评估后若风险不可接受，可保留可选的"子进程模式"，但这与"不起子进程"的决定冲突，需所有者确认（见待定问题）。

### 下载与安装

每个模型有一个来源列表；按顺序尝试，失败回退；支持断点（`Range`）；下载到临时文件，校验 SHA-256 与大小，通过后安装，失败则删除临时文件。应用数据根是所选 `settings.json` 的父目录。内置模型位于 `model/<fileName>`，插件模型位于 `model/plugins/<SHA-256(模型 ID + ":" + 内容 SHA-256)><原扩展名>`。识别需普通文件、精确大小、内容哈希及当前目录声明。保留旧运行库与未识别文件。下载可取消，进度以 `TaskEvent` 上报；目录变更通过订阅通知 `ui`。

### 任务

每种任务接收帧或样本与参数，返回帧、样本或结构化结果。前后处理沿用旧规则。对白停顿压缩在 16 kHz 单声道上用 Silero VAD，每帧 512 样本并携带上帧 64 点上下文及递归状态。检测沿用 0.50 起点、低于 0.35 的停顿判定、最短五帧及三帧两侧余量。把检测区间映射到原 48 kHz 立体声 PCM，输出 `dialogue.wav`。未检测到可保留对白时返回 `local_models.no_speech`。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct LocalModels { }
impl LocalModels {
    pub fn new(config: LocalModelConfig) -> Self;
    pub fn catalog(&self) -> Vec<ModelItem>;
    pub fn subscribe(&self) -> CatalogChanges;
    pub fn install(&self, model: ModelId, cancel: CancellationToken) -> LocalTask<()>;
    pub async fn remove(&self, approval: ModelRemoval) -> Result<(), LocalModelError>;
    pub fn run_image(&self, task: ImageTask, cancel: CancellationToken) -> LocalTask<ImageOutput>;
    pub fn run_video(&self, task: VideoTask, frames: FrameSource, cancel: CancellationToken) -> LocalTask<VideoOutput>;
    pub fn run_audio(&self, task: AudioTask, cancel: CancellationToken) -> LocalTask<AudioOutput>;
}

pub type LocalTask<Output> = (TaskId, impl Stream<Item = TaskEvent<Output>>);

pub struct ModelItem {
    pub id: ModelId,
    pub name: String,
    pub version: String,
    pub file_name: String,
    pub size: u64,
    pub installed: bool,
    pub installing: bool,
    pub can_run: bool,
    pub required: Vec<ModelId>,
    pub progress: Option<DownloadProgress>,
}

#[non_exhaustive]
pub enum ImageTask { Matting, Upscale { scale: u32 }, Depth, Normals, Lineart, Inpaint, FaceParts, HandPose, FaceDetect, PersonSegment }

#[non_exhaustive]
pub enum VideoTask { Interpolate { factor: u32 }, Upscale, Matting, Track }

#[non_exhaustive]
pub enum AudioTask { Transcribe { language: Option<String> }, Denoise, SeparateVocals, TightenSpeech { pause_ms: u16 } }
```

- `ModelItem.name` 与版本是技术名称（如 `Real-ESRGAN`、`×4`），**界面名称**（"图片与视频高清放大"）由 `ui` 用本地化键映射，键按 `ModelId` 派生。
- `ModelId` 沿用旧 ID 字符串（`teed`、`realEsrgan`……）。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `ModelStore` | `app`（经 `workspace`） | 列出已安装文件、安装下载完成的临时文件、删除；写入遵守工作区外的数据目录规则 |
| `PluginModelCatalog` | `app` | 插件提供的额外模型目录（旧 `pluginCatalog.ts`） |

测试用内存假 `ModelStore` 与本地假下载服务器。

### 事件与错误

`LocalModelError`（稳定码）：`local_models.not_installed`、`local_models.download_failed`、`local_models.checksum_mismatch`、`local_models.unsupported_backend`、`local_models.out_of_memory`、`local_models.invalid_input`、`local_models.no_speech`（无可保留对白）、`local_models.inference_failed`、`local_models.cancelled`。进度阶段码：`downloading`、`verifying`、`installing`、`loading`、`running`。

### 数据格式

- 模型文件：按旧目录布局，文件名与哈希必须与目录一致；未知文件保留，不删除。
- 目录数据：内置于本 crate（Rust 常量或随包 JSON），字段同旧 `ModelAsset`；插件目录经端口合并。
- 字幕输出：时间轴格式与旧版一致（以 `whisper.ts` 为准）。

### 并发与线程

任务在后台线程池；同一模型的并发调用遵循选定 ORT API 的借用与执行后端限制，每次推理拥有独立的运行选项；全局并发上限与内存预算由配置决定。方法不阻塞调用线程。

### 稳定性

任务枚举与错误为 `#[non_exhaustive]`；新增模型是新增目录项与任务变体。

## 对其他模块的要求

- `app` 连接 `media` 解码出的帧到 `run_video`，并保存输出；提供 `ModelStore`。
- `ui` 把 `ModelId` 映射为本地化名称与说明，管理页面展示 `ModelItem`；删除模型要用户确认（`ModelRemoval` 由 `app` 在确认后创建）。
- 日志：模型 ID、后端、输入尺寸、耗时、峰值内存；不记录输入内容。

## 验收与测试

以下验收待实现。运行 `cargo test -p local-models`，不联网（本地假服务器），模型用小型假 ONNX 或固定小模型：

- **目录**：每个条目的 ID、文件名、大小、SHA-256 与旧 `catalog.ts` 逐项一致（用脚本从 master 导出对比表）；来源顺序。
- **下载**：多源回退、断点续传、校验失败删除临时文件、取消、进度单调、并发下载同一模型去重。
- **安装与识别**：旧目录里已有的模型文件被识别为已安装；哈希不符的文件不被识别。
- **推理**：每类任务一组固定输入输出快照（小图、短音频），与旧版结果在容差内一致（旧版结果由 master 生成并保存为 fixtures）；分块拼接无缝；用可控的长调用验证 ORT 与 Whisper 主动取消、取消错误、晚到结果丢弃、任务退出与资源释放。
- **内存**：会话缓存淘汰；超大输入返回 `out_of_memory` 而不是崩溃。
- **对白停顿压缩**：固定单声道 VAD 概率和立体声夹具验证阈值两侧、短对白、段边缘、左右声道、无对白和取消。基于旧模型输出对照区间与 WAV 时长。
- **字幕**：固定音频的识别结果与时间轴格式。
- **后端**：执行后端选择与回退（有 GPU 时用，没有时回退 CPU），需要在各平台验证。
- **日志**：没有输入内容进入 `info` 及以上。

## 待定问题

- **进程内还是子进程推理**（仅所有者可决定）：进程内最简单但崩溃会带走应用；不允许子进程是既定决定。建议进程内加输入尺寸与内存上限，并在阶段 0 观察崩溃率。
- **执行后端**：CoreML、DirectML、CUDA 是否都要支持，以及随包的 ONNX Runtime 动态库分发方式与体积。
- **DeepFilterNet 与 Demucs**：库的许可证与可用性，是否改为 ONNX 导出模型。
- **插件模型目录**的格式与安全（下载来源白名单）。
- **节点侧算法**（补帧、字幕修复、跟踪）里哪些留在 `ui`，哪些进入本模块，读完 `packages/nodes/*` 对应文件后确定。
