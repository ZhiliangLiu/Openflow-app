# `media`

> 优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/media/`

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
| `packages/nodes/audioNode/src/audioWaveform.ts`、`components/audioPlayer.vue` | `getWaveformPeaks`、`toggleMute`、`setVolume` | 按区间合并各声道峰值、静音保留音量、进度与键盘操作 | 浏览器音频解码 |
| `packages/nodes/videoNode/src/components/videoActions.vue`、`videoPicture.ts`、`videoProductionTools.ts` | `run`、`createVideoChild`、`runPicture` 的 `adjust-video`、`runProductionTool` 的 `alignSubtitleTiming` | 派生节点与源边，抽音、拆分、剪辑、调色范围、单/双锚点校时与 WebVTT 输出 | Vue Flow 与浏览器 FFmpeg |
| `packages/nodes/frameAnalysisNode/src/videoAnalysis.ts`、`sceneDetector.ts`、`resultNodes.ts` | `analyzeVideo`、`createSceneDetector`、`useResultNodes` | 真实帧 PTS、adaptive/content 检测、分镜采样、产物命名与分组；AI 描述由 `app` 调用供应商 | 临时分段 RGB 文件、浏览器 FFmpeg 与 Vue Flow |
| `packages/asr/` | 浏览器原生语音识别 | **不迁移**：WebView 能力，原生版没有等价物；语音转文字改走 `local-models` 的 Whisper | 全部 |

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
| 音频 I/O | `cpal 0.18.2`（录音、输出）、`symphonia`（解码）、`rubato`（重采样）、`hound`（WAV）、`mp3lame-encoder` 或经 FFmpeg 编码 MP3 | 纯 Rust 路径优先 |
| 图像 | `image`、`fast_image_resize`、`imageproc` | 缩略图、分块缩放 |
| 异步与进程 | `tokio`（`process`）、`process-wrap 11.0.0`、`crossbeam-queue 0.3.14` | 复用锁定版进程包装器与无分配有界队列。Windows 用 Job Object，Unix 用进程组 |
| 下载与校验 | `reqwest`、`sha2` | FFmpeg 下载 |
| 临时目录 | `tempfile` | |

CPAL 0.18.2 为 Apache-2.0，Rust 最低版本 1.85，使用 macOS CoreAudio、Windows WASAPI、Linux ALSA 默认后端。Linux 构建需 ALSA 开发包 `libasound2-dev` 或发行版等价物。 [CPAL 0.18.2](https://docs.rs/crate/cpal/0.18.2)

FFmpeg 可执行文件的许可按具体构建的配置和编解码器核对。渠道保留 `auto/download/system`，发布需记录构建来源、校验、许可与第三方告知。 [FFmpeg 许可说明](https://ffmpeg.org/legal.html)

## 设计

### 任务模型

长操作使用一个 `TaskId`、`types::TaskEvent` 事件流与调用方传入的取消令牌。调度规则如下。

- **全局并发上限**：预览转换同时最多 2 个，其余转码按 CPU 核数限制；排队中取消即出队，不占用 FFmpeg 进程与临时磁盘。
- **子进程**：命令用参数数组启动（不经过 shell），不继承 `FFREPORT` 等环境变量；取消时终止整个进程树，等待管道关闭。
- **临时文件**：由 `app` 经 `workspace` 提供每个任务独占的临时目录和收尾句柄，Unix 权限 0700，Windows 限定当前用户。子进程在此暂存，结束后只清理本任务创建的文件。
- **输出限制**：输出超过上限视为失败，不返回截断结果。

### 播放

`MediaConfig` 接受由 `app` 创建的私有暂存根。工具运行只使用授权的系统 FFmpeg / ffprobe，可配置绝对路径；未配置时在系统搜索路径解析，缺失即返回 `media.ffmpeg_missing`。兼容预览和字节输入在私有暂存根中使用独占子目录；宿主提供的用户项目由 `workspace` 持有，FFmpeg 不使用其原路径。

播放器接受 `app` 授权且在会话期间稳定的本地输入。初始为暂停，解码第一张可呈现帧。视频按宽高比缩放到 `PlayerOptions` 的尺寸上限，默认 1920×1080，宽和高均不得超过 1920，总像素不得超过 1920×1080。帧为紧密排列的 RGBA8，先用受检查乘法验证 `width * height * 4`、上限和字节长度。帧以不可变共享字节持有；`shared_rgba` 克隆共享引用，不复制像素。音频专用源不产生图像帧。

- 用 FFmpeg 安全输入参数探测并选择实际视频流（排除附带封面）和第一条音频流。视频输出走 RGB(A) 原始帧管道，固定滤镜 `showinfo=checksum=0` 在 stderr 给出帧序号、尺寸与 PTS，`-fps_mode passthrough` 保留可变帧率。按序号将时间戳和完整帧配对，使用同一个媒体时间原点归一化音视频时钟，保留流起始偏移。配对丢失、尺寸动态异常、非法/倒退时间戳或半帧均停止并报 `media.decode_failed`。时间戳与帧匹配队列各最多两项，溢出时以受取消控制的流控暂停读取，避免从 stderr 解析通道把工作积压到 UI；非结构化诊断仅保留经脱敏的最后 2000 字符。
- FFmpeg 输出固定格式 PCM，按 CPAL 设备配置在解码侧重采样，音频队列容量最多 250 ms。回调仅取预分配队列中的样本，调整音量或静音，供给不足输出静音。用已播放的媒体样本数和音频回调时钟驱动播放进度；欠载时暂停媒体时钟。视频以音频时钟为准，播放超前的帧等到时刻再展示，迟到帧只取最新可展示帧。无音轨时用单调时钟。没有输出设备时有声源返回 `media.device_unavailable`，静音视频仍可播放。
- 播放速率接受有限的 0.5–2.0，实时播放的音频用 FFmpeg `atempo` 保持音高；变速从当前位置重建同步队列。音量接受有限的 0–1，静音单独保存。定位立即分配单调递增的代号，通过 `Player::seek` 返回；已关闭时返回 `None`。连续请求合并到最新代号，取消并等待旧管道退出后从关键帧解码到目标。视频只发布在目标处或目标之后的首帧。旧一代帧或音频不得进入新队列。后台变速和循环也可推进代号，接受方将已请求代号作为快照的最低可接收值。播放结束冻结时间与画面；开启循环时按同一定位规则回到起点。
- 播放状态与最新帧使用单值通知，订阅慢时合并，不堆积中间状态。状态通知序号随更新递增，同一帧重复出现时保持帧序号；暂停只为定位或首帧解码，达到目标后停止生产。关闭、取消或销毁播放器请求停止，释放子进程、喂给设备的队列和受控文件，最终确认一次 `Closed`。仅 `Player` 持有后台会话；订阅者可观察终态，但不得使会话保活。
- 当前播放器遇到解码不兼容时，`app` 可启动一次有界兼容预览并替换来源，沿用 [master 的转换限制](#master-参考)。缺失 FFmpeg、取消、超限、格式或来源被策略拒绝时直接返回对应错误，禁止换路径重试绕过策略。
- 波形独立异步计算。按 `bars` 个等时长区间取所有声道绝对峰值归一化到 0–1，默认由 UI 请求 128 桶，允许 1–512。无有效时长、无音轨或无有限样本时返回稳定错误，不发布空的成功结果。流式消费小块 PCM，不把完整音频读入内存。

### 媒体工具与帧分析

工具请求仅含类型化参数。移植 UI-22 的当前/首/尾帧截图、提取音轨、拆分音视频、音频/视频剪辑与变速、视频调色、字幕校时和帧分析。定位截图使用当前显示帧的媒体时间，工具重新解码并写出图片。首尾帧指第一张和最后一张真正解码出的帧；尾帧不得从标称结束时刻直接截取。剪辑要求 `start < end <= duration`，音频可按给定顺序拼接选中的区间并输出 WAV。导出变速保留 0.1–4.0 范围，FFmpeg `atempo` 按需组合；实时播放速率不受导出设置影响。截图输出 `frame.png`，抽音和拆分分别使用 `audio.mp3`、`video.mp4`。调色保留 `adjust-video` 的亮度 −1–1、对比度与饱和度 0–3、冷暖 −1–1、锐化 0–3。所有浮点参数要求有限。字幕校时只接受 ≤ 8 MiB 的 SRT/WebVTT，按单锚点平移或双锚点线性校时，裁剪到有效视频时长并导出 WebVTT。字幕文字不传给滤镜解释器。

帧分析输入为 `adaptive` / `content`、阈值、最短分镜时长及图片/片段/音轨复选框。默认 adaptive 阈值 3，切换到 content 默认 27；阈值 0 < x ≤ 255，最短时长 0–60 秒，默认 0.6 秒。至少勾选一项。按 `createSceneDetector` 的流式算法在最长边 256 px 的 RGB 上检测分镜，保留旧采样规则、起止、顺序和 `sceneManifest.json` 结构。在有真实帧的分镜中，按旧版 10% / 50% / 90% 选择三个实际帧 PTS 并去重；导出媒体按勾选项生成 `shotNNN.jpg`、`shotNNN.mp4` 与 `originalAudio.mp3`。关键帧取不晚于分镜中点的最近有效帧，片段按实际帧边界重编码。仅音轨时不跑画面检测；请求音轨但源无音轨时保留可用的画面产物和稳定的缺轨标记，无任何产物则返回 `media.unsupported_format`。

工具将产物限制在 `app` 提供的独占空暂存目录，总大小 512 MiB，单次运行最长 30 分钟，分析最多 4096 个分镜和 100 万条帧时间戳。大小、数量或时间达到上限时整体失败，不能将截断文件或报告作为成功返回。成功结果只携带单层相对文件名、媒体角色和报告，`app` 重新校验产物并负责发布、分组、创建连线、撤销和清理。片段重拍构建已连线的视频生成节点，不属于 FFmpeg 工具；文件转写经 `local-models`，分镜 AI 描述由 `app` 经供应商编排，须在用户触发时才读取并发送样本及关注提示。FFmpeg 可使用已配置的系统版本，播放器和工具不依赖 UI-24 的安装页面。

### 白模预演视频编码

`app` 把选定画幅的预演 RGBA8 帧流交给 `MediaEngine::encode_rgba_video`。宽和高必须为正偶数，长边为 1280 或 1920，总像素不超过 1920×1440，覆盖横屏、竖屏与 4:3。每帧尺寸和 `width * height * 4` 必须一致，帧号从 0 连续递增。编码器逐帧写 FFmpeg stdin，在当前帧写完前不读取下一帧；生产端必须显式发送成功终态，断流不是正常结束。取消、丢帧、缺帧、写管道失败或编码超限时终止整个进程树并返回错误。

编码用 24 fps、H.264、`yuv420p`、`faststart` 的无音轨 MP4，在仅供该操作使用的目录独占写入 `previs.mp4`。保留帧内容和顺序；音频及片头字幕由上游渲染契约决定，编码器只接受合成后的像素。编码最长 30 分钟、最多 43 200 帧，结果须小于 512 MiB。成功需得到至少一帧、FFmpeg 成功退出、FFprobe 核对尺寸、帧数、帧率与预期一致；只交还类型化暂存产物，由 `app` 发布。

### 录音

`cpal` 输入流写入有界环形缓冲，后台线程写 WAV（经 `app` 提供的接收器，不自行落盘），回调线程不分配、不加锁阻塞。电平通过事件周期性上报。

### 探测

用有界的 `ffprobe` 子进程读取结构化元数据，统一为 `MediaInfo`。探测与 FFmpeg 预览使用同一输入授权与自包含格式限制，限制运行时间、内存和返回大小。

## 契约（Contracts）

### 对外提供

```rust
pub struct MediaConfig { }
impl MediaConfig {
    pub fn new(scratch_directory: PathBuf) -> Self;
    pub fn with_system_binaries(self, ffmpeg: PathBuf, ffprobe: PathBuf) -> Self;
}

pub struct MediaEngine { }
impl MediaEngine {
    pub fn new(config: MediaConfig) -> Self;
    pub async fn probe(&self, source: MediaSource, cancel: &CancellationToken) -> Result<MediaInfo, MediaError>;
    pub fn preview(&self, source: MediaSource, kind: PreviewKind, cancel: CancellationToken) -> MediaTask<PreviewOutput>;
    pub fn thumbnail(&self, source: MediaSource, options: ThumbnailOptions, cancel: CancellationToken) -> MediaTask<Vec<u8>>;
    pub fn transcode(&self, job: TranscodeJob, cancel: CancellationToken) -> MediaTask<OutputFile>;
    pub fn convert_audio(&self, input: Vec<u8>, options: AudioConvertOptions, cancel: CancellationToken) -> MediaTask<ConvertedAudio>;
    pub fn pcm_to_wav(&self, pcm: &[u8], options: PcmOptions) -> Result<Vec<u8>, MediaError>;
    pub async fn open_player(&self, source: MediaSource, options: PlayerOptions, cancel: CancellationToken) -> Result<Player, MediaError>;
    pub async fn waveform(&self, source: MediaSource, bars: u16, cancel: CancellationToken) -> Result<Vec<f32>, MediaError>;
    pub async fn run_tool(&self, source: MediaSource, tool: MediaTool, output_directory: PathBuf, cancel: CancellationToken, progress: &(dyn Fn(MediaToolProgress) + Send + Sync)) -> Result<MediaToolOutput, MediaError>;
    pub async fn encode_rgba_video(&self, width: u32, height: u32, frames: &mut dyn RgbaVideoFrames, output_directory: PathBuf, cancel: CancellationToken) -> Result<MediaArtifact, MediaError>;
    pub fn start_recording(&self, options: RecordingOptions, sink: Box<dyn RecordingSink>) -> Result<Recorder, MediaError>;
    pub fn ffmpeg(&self) -> &FfmpegManager;
}

pub struct MediaTask<Output> { }
impl<Output> MediaTask<Output> {
    pub fn id(&self) -> &TaskId;
    pub async fn next(&mut self) -> Option<TaskEvent<Output>>;
}

pub enum MediaSource { Path(PathBuf), Bytes(Vec<u8>) }

pub enum PreviewKind { Video, Image, Audio }
pub struct PreviewOutput { pub bytes: Vec<u8>, pub mime_type: String }

pub struct MediaInfo { pub container: String, pub duration: Option<Duration>, pub video: Option<VideoStream>, pub audio: Option<AudioStream>, pub size_bytes: u64 }

#[derive(Clone, Debug)]
pub struct PlayerOptions { }
impl PlayerOptions {
    pub fn with_max_dimensions(self, width: u32, height: u32) -> Self;
}

pub struct Player { }
impl Player {
    pub fn play(&self);
    pub fn pause(&self);
    pub fn seek(&self, position: Duration) -> Option<u64>;
    pub fn set_volume(&self, volume: f32);
    pub fn set_muted(&self, muted: bool);
    pub fn set_rate(&self, rate: f32);
    pub fn set_looping(&self, looping: bool);
    pub fn close(&self);
    pub fn snapshot(&self) -> PlayerSnapshot;
    pub fn subscribe(&self) -> PlayerEvents;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PlayerState { Opening, Paused, Playing, Seeking, Ended, Failed(MediaError), Closed }

#[derive(Clone)]
pub struct PlayerSnapshot { }
impl PlayerSnapshot {
    pub fn sequence(&self) -> u64;
    pub fn generation(&self) -> u64;
    pub fn state(&self) -> &PlayerState;
    pub fn position(&self) -> Duration;
    pub fn duration(&self) -> Option<Duration>;
    pub fn frame(&self) -> Option<&VideoFrame>;
    pub fn volume(&self) -> f32;
    pub fn muted(&self) -> bool;
    pub fn rate(&self) -> f32;
}

#[derive(Clone)]
pub struct VideoFrame { }
impl VideoFrame {
    pub fn new(sequence: u64, pts: Duration, width: u32, height: u32, rgba: std::sync::Arc<[u8]>) -> Result<Self, MediaError>;
    pub fn sequence(&self) -> u64;
    pub fn pts(&self) -> Duration;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn rgba(&self) -> &[u8];
    pub fn shared_rgba(&self) -> std::sync::Arc<[u8]>;
}

pub struct PlayerEvents { }
impl PlayerEvents {
    pub async fn next(&mut self) -> Option<PlayerSnapshot>;
}

#[non_exhaustive]
pub enum FramePosition { At(Duration), First, Last }

#[non_exhaustive]
pub enum MediaTool {
    CaptureFrame { position: FramePosition },
    ExtractAudio,
    SplitAudioVideo,
    Trim { start: Duration, end: Duration },
    TrimAudio { segments: Vec<MediaTimeRange> },
    ChangeSpeed { rate: f32 },
    AdjustColor { brightness: f32, contrast: f32, saturation: f32, temperature: f32, sharpness: f32 },
    AlignSubtitles { subtitle: MediaSource, first: SubtitleAnchor, second: Option<SubtitleAnchor> },
    AnalyzeFrames { options: FrameAnalysisOptions },
}

pub struct MediaTimeRange { }
impl MediaTimeRange {
    pub fn new(start: Duration, end: Duration) -> Self;
}

pub struct SubtitleAnchor { }
impl SubtitleAnchor {
    pub fn new(subtitle_time: Duration, media_time: Duration) -> Self;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SceneDetection { #[default] Adaptive, Content }

pub struct FrameAnalysisOptions { }
impl FrameAnalysisOptions {
    pub fn new(method: SceneDetection) -> Self;
    pub fn with_threshold(self, threshold: f32) -> Self;
    pub fn with_min_scene_duration(self, duration: Duration) -> Self;
    pub fn with_outputs(self, frames: bool, clips: bool, audio: bool) -> Self;
}

pub struct MediaToolProgress { }
impl MediaToolProgress {
    pub fn stage(&self) -> types::StageCode;
    pub fn fraction(&self) -> f32;
}

pub struct MediaToolOutput { }
impl MediaToolOutput {
    pub fn artifacts(&self) -> &[MediaArtifact];
    pub fn analysis(&self) -> Option<&FrameAnalysisReport>;
}

#[non_exhaustive]
pub enum MediaArtifactRole { Image, Video, Audio, Subtitle, AnalysisManifest }

pub struct MediaArtifact { }
impl MediaArtifact {
    pub fn file_name(&self) -> &str;
    pub fn mime_type(&self) -> &str;
    pub fn role(&self) -> &MediaArtifactRole;
    pub fn scene_index(&self) -> Option<u32>;
}

pub struct FrameAnalysisReport { }
impl FrameAnalysisReport {
    pub fn duration(&self) -> Duration;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn audio_missing(&self) -> bool;
    pub fn source_video_offset(&self) -> Duration;
    pub fn source_video_stream_index(&self) -> u32;
    pub fn scenes(&self) -> &[FrameAnalysisScene];
}

pub struct FrameAnalysisScene { }
impl FrameAnalysisScene {
    pub fn index(&self) -> u32;
    pub fn start(&self) -> Duration;
    pub fn end(&self) -> Duration;
    pub fn sample_times(&self) -> &[Duration];
}

pub trait RgbaVideoFrames: Send {
    fn next(&mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<(u64, std::sync::Arc<[u8]>)>, MediaError>> + Send + '_>>;
}

pub struct FfmpegManager { }
impl FfmpegManager {
    pub async fn status(&self, mode: FfmpegMode) -> FfmpegStatus;
    pub fn install(&self, source: SourceId, cancel: CancellationToken) -> MediaTask<InstalledFfmpeg>;
}

pub enum FfmpegMode { Auto, Download, System }

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum MediaError {
    FfmpegRequired,
    UnsupportedFormat,
    TooLarge,
    Timeout,
    InvalidInput,
    DecodeFailed,
    EncodeFailed,
    DeviceUnavailable,
    PermissionDenied,
    DownloadFailed,
    ChecksumMismatch,
    Cancelled,
}

impl MediaError {
    pub fn code(&self) -> types::ErrorCode;
}
```

`MediaSource::Path` 仅用于调用方租约覆盖的经授权文件。通过路径启动子进程时，`app` 必须用 `Workspace::read_limited` 通过相对路径读出受限文件内容，再独占写入任务私有的输入快照。输入快照最多 100 MiB，与应用导入上限一致；已在项目内的更大文件返回 `media.too_large`。禁止只对原路径 `stat` 后交给 FFmpeg 再打开。使用文件路径的第二份输入也走同一路径；`MediaSource::Bytes` 仍要经过相同格式、尺寸和体积限制，使用 `MediaConfig` 私有根下的独占输入快照。输入采用原版自包含白名单、`-protocol_whitelist file`、最多 32 流，MOV 禁用外部引用。进程固定 argv、工作目录和环境，FFmpeg 不接触工作区原路径、网络或操作者输入的滤镜。输入源租约必须保留到全部管道退出。

`PlayerEvents::next` 第一次返回订阅时最新快照，再仅返回新的快照序号；终态发完后返回 `None`。新定位清空当前快照的帧，订阅者可等新序号首帧再替换原图。播放器控制非阻塞；对非法浮点控制值保持上次有效值，合法位置夹在 0 与已知时长之间。无效 `PlayerOptions`、工具参数、字幕和检测设置返回 `media.invalid_input`。工具报告持久化的字段与旧 manifest 一致，相对路径由 `app` 解析与重写；对已存在报告 UI 只读展示，未知字段原样保留。`PlayerOptions::default()` 使用 1920×1080 预览限制；`FrameAnalysisOptions::default()` 等价 `FrameAnalysisOptions::new(SceneDetection::Adaptive)`。进度码 `media.probing`、`media.analyzing`、`media.exporting`、`media.transcoding` 仅记录阶段，实数比例在 0–1 内单调且在成功时到 1。分镜输出默认勾选图片、片段和音轨，`SceneDetection::Content` 通过 `FrameAnalysisOptions::new` 选用对应阈值。

`TranscodeJob` 以数据形式描述（输入、输出路径或字节、编码器、码率、裁剪、滤镜），**不暴露任意命令行**；需要自定义的"媒体工具"通过受限的参数模板实现，参数经白名单校验，禁止间接 I/O（`concat` 清单、网络协议）。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `RecordingSink` | `app` | 接收录音数据块，由 `app` 通过 `workspace` 落盘 |
| `OutputLocation`（由 `app` 经 `workspace` 分配） | `app` | 转码私有暂存位置。调用方验证产物后经 `workspace` 发布到用户目标 |

### 事件与错误

`MediaError`（稳定码）：`media.ffmpeg_missing`（`FfmpegRequired`，`ui` 询问是否下载）、`media.unsupported_format`（对应 422）、`media.too_large`（413）、`media.timeout`（504）、`media.invalid_input`（工具请求不合法）、`media.decode_failed`、`media.encode_failed`、`media.device_unavailable`（录音或播放设备不可用）、`media.permission_denied`（麦克风权限）、`media.download_failed`、`media.checksum_mismatch`、`media.cancelled`。进度的 `stage` 为稳定阶段码（`media.probing`、`media.transcoding`、`media.analyzing`、`media.exporting`、`downloading`、`verifying`、`installing`）。

### 数据格式

模块不直接持久化用户数据。`sceneManifest.json` 是既有帧分析交换产物，发布时保持旧字段名、相对引用、时长单位（秒）与未知字段。FFmpeg 下载目录与模式设置由 `app` 提供与存取（设置在 `workspace` 的 `settings.json` 中，沿用旧键）。

### 并发与线程

任务在后台线程池，不阻塞调用线程；`Player` 内部有解码线程与音频回调线程，对外方法线程安全、非阻塞；`PlayerSnapshot::frame` 借用共享像素句柄。录音回调线程不得分配或等待锁。

### 稳定性

`MediaError`、`MediaSource`、事件阶段码为 `#[non_exhaustive]`；新增格式与工具不改契约。

## 对其他模块的要求

- `ui` 经 [app 装配](app.md) 观察播放器状态和帧。音画时钟由 `media` 管理，UI 合成与渲染遵循 [UI 规格](ui.md)。
- `app` 为每个任务给出输出位置，并在成功后交给 `workspace` 保存；失败时清理临时文件。
- 日志：记录格式、尺寸、时长、耗时、退出码；不记录文件内容与工作区外的完整路径；FFmpeg 的 stderr 只保留末尾 2000 字符放入 `debug`。

## 验收与测试

验收项如下。运行 `cargo test -p media`，使用 `tests/fixtures/` 里的小样本（几 KB 的音视频、图片，生成脚本放在 fixtures 里）：

- **探测**：各常见容器与编码；损坏文件返回错误而不是 panic；畸形 WAV 头声称超长被拒绝。
- **预览**：视频、图片、音频各一例，输出格式、尺寸（偶数）、元数据已去除；输出超过上限返回 `too_large` 而不是截断；播放列表、网络协议、MOV 外部引用被拒绝；并行超过 2 个排队，排队中取消不启动进程；超时返回 `timeout`。
- **转码与导出**：参数映射；进度单调；取消终止整个进程树，没有残留进程与临时文件（用进程列表检查）。
- **音频**：WAV 裁剪、重采样、MP3 编码；与 master 同一输入的输出时长、采样率一致（样本级差异允许）；PCM 各格式转 WAV。
- **播放**：带可变帧间距和起始偏移的小样本中，定位到目标后的第一张有效帧，音视频对齐误差不超过单帧间距或 40 ms 中较大者。虚拟时钟覆盖耳机不可用、仅音频、仅视频、播放结束、暂停、快速二次定位、变速与循环。订阅合并只保留末帧，关闭后管道和租约归零。
- **编解码闭环**：白模预演流能生成顺序正确的 24 fps MP4；竖屏与 4:3 尺寸受支持，断流、跳序、非法字节数和取消不返回有效文件。
- **工具与帧分析**：安全 argv、裁剪/调色边界、波形峰值、两锚点校时、VFR 分镜键帧和清单兼容；批量取消、超限、非法参数和失败后不发布任何产物。
- **录音**：用虚拟设备或回放源；回调线程无分配（用 `assert_no_alloc` 或自检）；停止后数据完整。
- **FFmpeg 管理**：模式 `auto/download/system` 的状态；下载进度、取消、校验失败、安装失败（用本地假服务器与假包）。
- **安全**：命令不经过 shell；路径含空格与特殊字符；环境变量过滤；`TranscodeJob` 无法注入参数。
- **预览性能门槛**：在三平台用相同素材测拖动定位的画面首帧延迟、长时间播放音画偏差、多个节点同时预览的掉帧、CPU 与峰值内存。按 §1.2 的对照基线判定，子进程路径有明确缺口时才对相同用例比较绑定。
- **平台**：Windows 子进程树终止、路径编码；macOS 麦克风权限；Linux 音频后端；需要在对应平台手动或 CI 验证。
- **性能**：1080p 视频定位延迟、缩略图吞吐、播放时 CPU 占用（对照 `MIGRATION_PLAN.md` §1 的指标）。

UI-22 所需实现与验收命令见 [media 施工单](../tasks/media.md)。

## 待定问题

- **FFmpeg 分发**（仅所有者可决定）：按发布渠道核定可随包携带的 FFmpeg 构建及其许可，或保留系统查找和下载。
- **可选优化**：子进程基线未达到定位、同步或多节点目标时，比较硬件解码和绑定的性能、进程隔离及分发成本。
- **MP3 编码器**：`mp3lame-encoder`（LAME，LGPL）还是经 FFmpeg。
- **录音格式与采样率**：旧版浏览器录音的参数；原生版默认值。
- **"媒体工具"的参数模板**：旧版 `MediaTool` 允许的字段范围与安全边界，需要在读完 `mediaTools.ts` 与 `routes/ffmpeg/execute.ts` 后确定。
- **语音识别**：旧版 `@openflow/asr` 依赖浏览器；原生版是否提供麦克风实时识别（需要流式 Whisper）还是只做文件转写。
