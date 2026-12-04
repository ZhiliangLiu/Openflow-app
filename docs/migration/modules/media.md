# `media`

> 状态：契约草案　优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/media/`

## 职责

本机媒体的"处理"，不含生成（生成在 `providers`）、不含 AI 推理（在 `local-models`）。输入输出都是字节、文件路径（由 `app` 提供的已授权路径）或值，**不决定把结果放在哪里**。

- **探测**：读取图片、视频、音频的格式、尺寸、时长、帧率、编码信息。
- **预览与缩略图**：生成兼容预览（视频转 H.264/AAC MP4、图片转 PNG、音频转 MP3）、缩略图、首帧、波形数据。
- **转码与导出**：按参数转码、裁剪、合并、导出，每个任务独立进度、取消与结果。
- **播放**：解码音视频帧与音频样本，向 `ui` 提供可呈现的帧与可播放的音频流，同步与定位。
- **录音**：麦克风采集、电平、保存为 WAV。
- **音频处理**：WAV 裁剪、重采样、编码为 MP3；PCM 转 WAV。
- **FFmpeg 管理**：检测系统或下载版本、下载安装（带进度与校验）、状态查询。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/media/preview.ts` | 兼容预览：同一进程最多并行 2 个转换，等待最多 2 分钟，取消即出队；总时限 120 秒；输入只接受自包含媒体，禁止播放列表、文件序列、网络协议（`-protocol_whitelist file`），按格式白名单；MOV 额外禁外部轨道引用；输出上限 100 MB，达到上限视为失败而不是返回截断结果；视频转 H.264（`preset fast`、`crf 18`、偶数尺寸、`yuv420p`）加 AAC 192k 立体声与 `faststart`；图片取首帧转 PNG（可限制最大像素）；音频转 MP3 192k 48kHz 立体声；去除元数据；使用 `mkdtemp` 的临时目录，清理前确认目录确实在系统临时目录下 | 以上全部限制与参数（它们是安全与兼容的约定）；错误分类：格式不支持 422、超限 413、超时 504 | `Bun.spawn`、HTTP 状态码（改为错误码） |
| `apps/server/src/utils/media/audioProcessor.ts` | 音频转换：只接受 WAV，转 WAV 或 MP3；裁剪起止秒、采样率、比特率（默认 128）；最大长度按 48kHz 立体声 30 分钟估算以防畸形 WAV 头 | 参数语义、30 分钟估算上限 | `wavefile`、`lamejs` |
| `apps/server/src/utils/ffmpeg/index.ts`、`routes/ffmpeg/`（`cancel`、`download`、`events`、`execute`、`progress`、`status`）、`packages/ffmpeg/src/` | FFmpeg 管理：模式 `auto/download/system`；下载状态 `idle/downloading/verifying/installing/completed/error/cancelled`（`received`、`total`）；平台目标 `<平台>-<架构>`，Windows ARM64 复用 x64；`ffmpeg` 与 `ffprobe` 状态与版本；执行、取消、进度、事件流 | 模式与状态机；下载校验与取消；平台表 | 浏览器端 FFmpeg（`browserTypes`、`remote`、`workerClient`）、HTTP 路由壳 |
| `packages/nodeShared/src/mediaPreview.ts`、`mediaCommands.ts`、`mediaTools.ts`、`pcmPreview.ts` | 节点侧预览与"媒体工具"（`MediaTool`、`ToolField`、`MediaToolContext`、`MediaToolRunner`）：把 FFmpeg 命令封成可配置工具；PCM 格式 `u8`、`s16le`、`s24le`、`s32le`、`f32le` 及大端；PCM 转 WAV（u8/s16le 直接封装，其余降为 16 位） | 工具字段与结果形状（`ui` 的工具面板依赖）；PCM 格式表 | Vue 组合式函数 |
| `packages/nodes/audioNode/`、`videoNode/`、`imageNode/`（`texturePixels.ts`、`upscaleTiles.ts`、`imageCanvas.ts` 等） | 节点内的媒体算法：缩放分块、纹理像素、画布合成 | 算法的输入输出与分块规则；与模型推理有关的部分归 `local-models` | 与 Vue 组件耦合的部分 |
| `apps/web/src/components/videoPlayer.vue`、`packages/nodes/videoNode/src/components/videoPlayer.vue` | 播放器行为：播放、暂停、定位、音量、倍速、静音 | 行为清单（定位后音画同步、循环、结束事件） | 属于 `ui` 渲染 |
| `packages/asr/` | 浏览器原生语音识别 | **不迁移**：WebView 能力，新版没有等价物；语音转文字改走 `local-models` 的 Whisper | 全部 |

## 边界（不做什么）

- **不调用供应商 API**，不做 AI 推理；去噪、人声分离、抠图、补帧、超分归 `local-models`。
- **不决定存放位置**：不写工作区文件；输出写到 `app` 指定的临时位置或返回字节，之后由 `workspace` 落盘。
- **不渲染**：解码出的帧交给 `ui`（由 `ui` 上传 GPU 纹理）；播放控件在 `ui`。
- **不管理素材目录**（`workspace` 的职责）。
- **不依赖**除 `types`、`logging` 之外的业务 crate。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 解码、转码、探测 | 首阶段 `ffmpeg` / `ffprobe` 子进程 | 探测、预览、导出沿用旧命令约束。进程内绑定的选用条件见 [迁移方案 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) |
| 音频 I/O | `cpal`（录音、输出）、`symphonia`（解码）、`rubato`（重采样）、`hound`（WAV）、`mp3lame-encoder` 或经 FFmpeg 编码 MP3 | 纯 Rust 路径优先 |
| 图像 | `image`、`fast_image_resize`、`imageproc` | 缩略图、分块缩放 |
| 异步与进程 | `tokio`（`process`） | 子进程需要树级终止：Windows 用 Job Object，Unix 用进程组 |
| 下载与校验 | `reqwest`、`sha2` | FFmpeg 下载 |
| 临时目录 | `tempfile` | |

FFmpeg 可执行文件的许可按具体构建的配置和编解码器核对。渠道保留 `auto/download/system`，发布需记录构建来源、校验、许可与第三方告知。 [FFmpeg 许可说明](https://ffmpeg.org/legal.html)

## 设计

### 任务模型

长操作使用一个 `TaskId`、`types::TaskEvent` 事件流与调用方传入的取消令牌。调度规则如下。

- **全局并发上限**：预览转换同时最多 2 个，其余转码按 CPU 核数限制；排队中取消即出队，不占用 FFmpeg 进程与临时磁盘。
- **子进程**：命令用参数数组启动（不经过 shell），不继承 `FFREPORT` 等环境变量；取消时终止整个进程树，等待管道关闭。
- **临时文件**：由 `app` 经 `workspace` 提供每个任务独占的临时目录和收尾句柄，Unix 权限 0700，Windows 限定当前用户。子进程在此暂存，结束后只清理本任务创建的文件。
- **输出限制**：输出超过上限视为失败，不返回截断结果。

### 播放

解码线程产出带时间戳的视频帧与音频块；音频是主时钟，视频按音频时钟丢帧或等待；定位时清空队列并从最近关键帧解码到目标。向 `ui` 暴露的是"最新帧句柄"与播放状态，不暴露解码器。

### 录音

`cpal` 输入流写入有界环形缓冲，后台线程写 WAV（经 `app` 提供的接收器，不自行落盘），回调线程不分配、不加锁阻塞。电平通过事件周期性上报。

### 探测

用有界的 `ffprobe` 子进程读取结构化元数据，统一为 `MediaInfo`。探测与 FFmpeg 预览使用同一输入授权与自包含格式限制，限制运行时间、内存和返回大小。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct MediaEngine { }
impl MediaEngine {
    pub fn new(config: MediaConfig) -> Self;
    pub async fn probe(&self, source: MediaSource, cancel: &CancellationToken) -> Result<MediaInfo, MediaError>;
    pub fn preview(&self, source: MediaSource, kind: PreviewKind, cancel: CancellationToken) -> MediaTask<PreviewOutput>;
    pub fn thumbnail(&self, source: MediaSource, options: ThumbnailOptions, cancel: CancellationToken) -> MediaTask<Vec<u8>>;
    pub fn transcode(&self, job: TranscodeJob, cancel: CancellationToken) -> MediaTask<OutputFile>;
    pub fn convert_audio(&self, input: Vec<u8>, options: AudioConvertOptions, cancel: CancellationToken) -> MediaTask<ConvertedAudio>;
    pub fn pcm_to_wav(&self, pcm: &[u8], options: PcmOptions) -> Result<Vec<u8>, MediaError>;
    pub fn open_player(&self, source: MediaSource) -> Result<Player, MediaError>;
    pub fn start_recording(&self, options: RecordingOptions, sink: Box<dyn RecordingSink>) -> Result<Recorder, MediaError>;
    pub fn ffmpeg(&self) -> &FfmpegManager;
}

pub type MediaTask<Output> = (TaskId, impl Stream<Item = TaskEvent<Output>>);

pub enum MediaSource { Path(PathBuf), Bytes(Vec<u8>) }

pub enum PreviewKind { Video, Image, Audio }
pub struct PreviewOutput { pub bytes: Vec<u8>, pub mime_type: String }

pub struct MediaInfo { pub container: String, pub duration: Option<Duration>, pub video: Option<VideoStream>, pub audio: Option<AudioStream>, pub size_bytes: u64 }

pub struct Player { }
impl Player {
    pub fn play(&self);
    pub fn pause(&self);
    pub fn seek(&self, position: Duration);
    pub fn set_volume(&self, volume: f32);
    pub fn set_rate(&self, rate: f32);
    pub fn current_frame(&self) -> Option<VideoFrame>;
    pub fn state(&self) -> PlayerState;
    pub fn subscribe(&self) -> PlayerEvents;
}

pub struct FfmpegManager { }
impl FfmpegManager {
    pub async fn status(&self, mode: FfmpegMode) -> FfmpegStatus;
    pub fn install(&self, source: SourceId, cancel: CancellationToken) -> MediaTask<InstalledFfmpeg>;
}

pub enum FfmpegMode { Auto, Download, System }
```

`TranscodeJob` 以数据形式描述（输入、输出路径或字节、编码器、码率、裁剪、滤镜），**不暴露任意命令行**；需要自定义的"媒体工具"通过受限的参数模板实现，参数经白名单校验，禁止间接 I/O（`concat` 清单、网络协议）。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `RecordingSink` | `app` | 接收录音数据块，由 `app` 通过 `workspace` 落盘 |
| `OutputLocation`（由 `app` 经 `workspace` 分配） | `app` | 转码私有暂存位置。调用方验证产物后经 `workspace` 发布到用户目标 |

### 事件与错误

`MediaError`（稳定码）：`media.ffmpeg_missing`（`FfmpegRequired`，`ui` 询问是否下载）、`media.unsupported_format`（对应 422）、`media.too_large`（413）、`media.timeout`（504）、`media.decode_failed`、`media.encode_failed`、`media.device_unavailable`（录音设备）、`media.permission_denied`（麦克风权限）、`media.download_failed`、`media.checksum_mismatch`、`media.cancelled`。进度的 `stage` 为稳定阶段码（`probing`、`transcoding`、`downloading`、`verifying`、`installing`）。

### 数据格式

不持久化数据。FFmpeg 下载目录与模式设置由 `app` 提供与存取（设置在 `workspace` 的 `settings.json` 中，沿用旧键）。

### 并发与线程

任务在后台线程池，不阻塞调用线程；`Player` 内部有解码线程与音频回调线程，对外方法线程安全、非阻塞；`current_frame` 返回引用计数的帧句柄。录音回调线程不得分配或等待锁。

### 稳定性

`MediaError`、`MediaSource`、事件阶段码为 `#[non_exhaustive]`；新增格式与工具不改契约。

## 对其他模块的要求

- `ui` 把 `VideoFrame` 上传为纹理并负责呈现与同步显示；播放控件调用 `Player`。
- `app` 为每个任务给出输出位置，并在成功后交给 `workspace` 保存；失败时清理临时文件。
- 日志：记录格式、尺寸、时长、耗时、退出码；不记录文件内容与工作区外的完整路径；FFmpeg 的 stderr 只保留末尾 2000 字符放入 `debug`。

## 验收与测试

以下验收待实现。运行 `cargo test -p media`，使用 `tests/fixtures/` 里的小样本（几 KB 的音视频、图片，生成脚本放在 fixtures 里）：

- **探测**：各常见容器与编码；损坏文件返回错误而不是 panic；畸形 WAV 头声称超长被拒绝。
- **预览**：视频、图片、音频各一例，输出格式、尺寸（偶数）、元数据已去除；输出超过上限返回 `too_large` 而不是截断；播放列表、网络协议、MOV 外部引用被拒绝；并行超过 2 个排队，排队中取消不启动进程；超时返回 `timeout`。
- **转码与导出**：参数映射；进度单调；取消终止整个进程树，没有残留进程与临时文件（用进程列表检查）。
- **音频**：WAV 裁剪、重采样、MP3 编码；与 master 同一输入的输出时长、采样率一致（样本级差异允许）；PCM 各格式转 WAV。
- **播放**：定位精度；音画同步偏差在阈值内（固定样本，非实时模式下用虚拟时钟）；结束事件；暂停与恢复。
- **录音**：用虚拟设备或回放源；回调线程无分配（用 `assert_no_alloc` 或自检）；停止后数据完整。
- **FFmpeg 管理**：模式 `auto/download/system` 的状态；下载进度、取消、校验失败、安装失败（用本地假服务器与假包）。
- **安全**：命令不经过 shell；路径含空格与特殊字符；环境变量过滤；`TranscodeJob` 无法注入参数。
- **预览性能门槛**：在三平台用相同素材测拖动定位的画面首帧延迟、长时间播放音画偏差、多个节点同时预览的掉帧、CPU 与峰值内存。按 §1.2 的对照基线判定，子进程路径有明确缺口时才对相同用例比较绑定。
- **平台**：Windows 子进程树终止、路径编码；macOS 麦克风权限；Linux 音频后端；需要在对应平台手动或 CI 验证。
- **性能**：1080p 视频定位延迟、缩略图吞吐、播放时 CPU 占用（对照 `MIGRATION_PLAN.md` §1 的指标）。

## 待定问题

- **FFmpeg 分发**（仅所有者可决定）：按发布渠道核定可随包携带的 FFmpeg 构建及其许可，或保留系统查找和下载。
- **可选优化**：子进程基线未达到定位、同步或多节点目标时，比较硬件解码和绑定的性能、进程隔离及分发成本。
- **MP3 编码器**：`mp3lame-encoder`（LAME，LGPL）还是经 FFmpeg。
- **录音格式与采样率**：旧版浏览器录音的参数；新版默认值。
- **"媒体工具"的参数模板**：旧版 `MediaTool` 允许的字段范围与安全边界，需要在读完 `mediaTools.ts` 与 `routes/ffmpeg/execute.ts` 后确定。
- **语音识别**：旧版 `@openflow/asr` 依赖浏览器；新版是否提供麦克风实时识别（需要流式 Whisper）还是只做文件转写。
