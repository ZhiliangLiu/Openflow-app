# media 施工单

## 1. 概览

`media` 负责本地媒体探测、播放与处理。这里交付 [UI-22](ui.md#ui-22-视频音频播放c6与媒体内置节点视频--音频--帧分析) 所需的解码、波形、兼容预览、媒体工具与帧分析，以及 UI-25 使用的预演视频编码。契约、限额及安全边界见 [media 模块规格](../modules/media.md)，调用和产物发布由 [app 装配](app.md) 负责。

## 2. 实施者规则

- 只修改各任务列出的文件。代码无注释，生产代码不用 `unwrap`、`panic!` 或 `unsafe`；Rust 模块用同级文件。
- 使用规格选定的依赖，锁文件只解析所需变更；通过 [迁移规则](../AGENTS.md#完成条件独立交付) 规定的构建、格式、Clippy、测试与依赖检查。
- 不执行任意外部命令、脚本或用户提供的参数模板。媒体处理只消费已授权快照和独占暂存目录。测试使用临时目录、合成媒体及假的播放器时钟 / 样本输出，网络和真实用户目录不进入测试。

## 3. 依赖图与并行

| 波次 | 任务 | 前置 |
|---|---|---|
| 1 | M1 输入验证、探测与兼容预览 | 无 |
| 2 | M2 播放与波形、M3 类型化工具与帧分析、M4 预演视频编码，可并行 | M1 |

M1 独占清单、锁文件、crate 根及契约文件，在第一波声明并预置可编译的播放和工具桩。M2–M4 各自填充独占实现与测试文件，合并后由模块负责人运行 §7。根锁文件与同时实施的其他 crate 串行同步。

## 4. 最终文件树

| 文件 | 所有者与用途 |
|---|---|
| `Cargo.lock`、`crates/media/Cargo.toml` | M1，依赖解析 |
| `crates/media/src/media.rs`、`crates/media/src/contracts.rs` | M1，crate 入口、公开接口、校验构建器、稳定错误码 |
| `crates/media/src/ffmpeg.rs` | M1，固定参数构建、授权输入限制、执行器、探测和兼容预览 |
| `crates/media/src/playback.rs` | M1 创建桩、M2 填充，播放、音频设备、状态订阅、波形 |
| `crates/media/src/tools.rs`、`crates/media/src/scene_detection.rs` | M1 创建桩、M3 填充，处理工具、分镜分析和报告 |
| `crates/media/src/video_export.rs` | M1 创建桩、M4 填充，预演 RGBA 视频编码 |
| `crates/media/tests/fixtures/generate.sh` | M1，使用本地 FFmpeg 生成可重复的媒体夹具 |
| `crates/media/tests/ffmpeg.rs` | M1，自包含探测、预览、限额和取消测试 |
| `crates/media/tests/playback.rs` | M2，合成媒体与虚拟播放时钟用例 |
| `crates/media/tests/tools.rs` | M3，参数映射、产物校验和分镜报告兼容 |
| `crates/media/tests/video_export.rs` | M4，预演流编码、顺序验证与取消 |

## 5. 数据流

```text
app 租赁输入快照 → media 安全探测 → 播放器 → 最新快照 → app → UI
                                 ├─ 波形 → 归一化峰值
                                 └─ 处理工具 → 暂存产物与报告 → app 验证与发布
trumanmap → app 受控帧流 → media 编码器 → MP4 暂存产物 → app 发布
```

## 6. 任务

### M1 输入验证、探测与兼容预览

- **目的**　在为播放器和工具建立同一 FFmpeg 输入策略，验证媒体大小、格式和输出后再向宿主交付结果。
- **前置**　读取 `master:apps/server/src/utils/media/preview.ts` 的 `createPreview`、`acquirePreview`，保留预览并发、等待时限、协议与容器约束、编码和输出上限。对照 `crates/connectors/src/browser.rs` 内现有 Unix 进程组和 Windows Job Object 的 `process-wrap` 接线。
- **文件**　修改 `Cargo.lock`、`crates/media/Cargo.toml`（加入与现有锁文件一致的 `process-wrap 11.0.0`、`crossbeam-queue 0.3.14`、Tokio、Serde/JSON，以及 `cpal 0.18.2`；复用现有 `tempfile` 版本分配私有中间目录）；修改 `crates/media/src/{media,contracts}.rs`（模块声明、契约）；创建 `crates/media/src/ffmpeg.rs`，以及 `crates/media/src/{playback,tools,scene_detection,video_export}.rs` 的后续任务入口桩；创建 `crates/media/tests/ffmpeg.rs` 和 `crates/media/tests/fixtures/generate.sh`。
- **接口**　实现 [media 规格公开接口](../modules/media.md#对外提供) 中的 `MediaConfig`、`MediaEngine::{new,probe,preview}`、`MediaTask::{id,next}`、`MediaSource`、`MediaInfo`、`PreviewKind` 与 `PreviewOutput`。由 M1 写出 M2–M4 依赖的所有公开类型、构建器和方法签名；尚未填充的方法返回类型化不可用错误，禁止成功空结果。供 M2/M3 的内部入口 `pub(crate) async fn player_input(&self, source: &MediaSource, cancel: &CancellationToken) -> Result<LocalInput, MediaError>` 验证输入并保留文件租约。内部 `LocalInput` 只提供已检查的输入路径和固定 demuxer 参数，通过同一 `ffmpeg.rs` 子进程包装器启动探测、预览、解码和导出。
- **步骤**
  1. 在 `contracts.rs` 定义稳定错误转换和类型，入口先检查取消。用 `crates/media/Cargo.toml` 解析所需依赖。
  2. 在 `ffmpeg.rs` 复用每平台的 `process-wrap` 安全模式。对允许的输入统一检查格式、大小、MOV 外部引用和读取期限。使用独占目录内的固定路径，不拼接命令行。每个任务取消时杀进程树，然后等待退出、管道关闭和暂存释放。
  3. 探测输出用有界 JSON 读取（最多 1 MiB，最多 32 流），仅提取规格字段。兼容预览沿用 `createPreview` 的转码参数，保留 2 个同时转换、120 秒排队上限和 120 秒运行时限。到达输出上限或产物为空时失败。
  4. 在夹具生成器中构造微型自包含 H.264/AAC MP4、仅音频 WAV、仅视频的可变帧率 MP4 和带失效外部引用的探测样本。使用纯合成图样和测试音，不下载内容。
- **注意事项与陷阱**　路径后缀或 MIME 不能代替实际容器检测。不把 FFmpeg 输出的文件名、环境变量、stderr 原文或截断产物交给 UI。
- **日志**　探测开始与完成记录格式、字节数、耗时和稳定错误码，预览记录任务 ID、阶段、取消与出口码。不得记录源路径、URL 或正文。
- **i18n**　无业务文案。错误与阶段经 [UI-22](ui.md#ui-22-视频音频播放c6与媒体内置节点视频--音频--帧分析) 的稳定码和阶段映射呈现。
- **测试**　`ffmpeg.rs` 覆盖本地真实探测、三类兼容预览、错误格式、无媒体流、播放列表与 MOV 外部引用、输入和输出限额、排队取消和运行中终止子进程。无硬件参与。
- **完成条件**　`cargo build -p media --locked`、`cargo test -p media --test ffmpeg --locked` 成功，测试实际运行且不因缺 FFmpeg 静默通过。

### M2 播放与波形

- **目的**　交付与 UI 生命周期无关的音视频播放、最新画面和波形接口。
- **前置**　M1。读取 `master:apps/web/src/components/videoPlayer.vue` 的 `handleKeydown`、`destroyPlayer`，以及 `master:packages/nodes/audioNode/src/audioWaveform.ts` 的 `getWaveformPeaks`。对照 `master:packages/nodes/frameAnalysisNode/src/videoAnalysis.ts` 的 `detectScenes`，复用帧时间戳与字节对齐规则。
- **文件**　填充 `crates/media/src/playback.rs` 中 M1 预置接口；创建 `crates/media/tests/playback.rs`。
- **接口**　填充 [播放契约](../modules/media.md#播放) 指定的 `MediaEngine::{open_player,waveform}`、`Player` 方法、`PlayerEvents::next` 和 `PlayerSnapshot` 的状态更新。复用 M1 的 `VideoFrame::new` 构建器及受限输入包装器。
- **步骤**
  1. 在 `playback.rs` 启动单一播放器会话，用独立所有者持有解码子进程和 CPAL 音频设备；在后台生成数据，回调只取预分配的固定容量队列。
  2. 以媒体 PTS 对齐音视频，用实际设备样本进度推进时间，按规格合并快照、限制解码队列、丢弃旧定位结果并处理结束、变速、静音和循环。
  3. 实现 `waveform` 按目标桶数流式取峰值。在播放器测试中注入可控消费样本时钟，验证无真实音频设备也能复现状态与同步行为。
- **注意事项与陷阱**　不能按平均 FPS 推断 VFR PTS。不要在音频回调中等待或分配。暂停后再次定位需要且只需要展示目标首帧。关闭时终止所有播放器进程，观察订阅不得保住会话。
- **日志**　`debug` 记录打开、定位请求合并、结束和取消，字段为会话 ID、序号、媒体时刻、耗时与稳定错误码。无源码路径和样本内容。
- **i18n**　无业务文案。由 UI-22 映射媒体设备错误和播放器状态。
- **测试**　`playback.rs` 验证虚拟设备时钟音画同步、快速定位旧帧丢弃、最后画面、暂停、变速、循环、视频与纯音频、关停资源归零和波形峰值。至少一个用例用 M1 生成的真实 VFR 媒体而不是全套假解码。
- **完成条件**　`cargo test -p media --test playback --locked` 成功。真实输出设备与画面上传按 UI 验收的三平台要求补足。

### M3 类型化媒体工具与帧分析

- **目的**　使 UI 能安全提交媒体处理请求，并取得可由 app 统一发布的完整产物和分镜报告。
- **前置**　M1。阅读 `master:packages/nodes/videoNode/src/components/videoActions.vue` 的 `run`，`master:packages/nodes/videoNode/src/videoPicture.ts` 的 `runPicture`，`master:packages/nodes/videoNode/src/videoProductionTools.ts` 的 `runProductionTool`，`master:packages/nodes/frameAnalysisNode/src/videoAnalysis.ts` 的 `analyzeVideo` 以及相邻的 `sceneDetector.ts` 的 `createSceneDetector`。保留旧参数边界、裁剪和报告字段。
- **文件**　填充 `crates/media/src/tools.rs`、`crates/media/src/scene_detection.rs`；创建 `crates/media/tests/tools.rs`，另创建 `crates/media/tests/fixtures/frame_analysis_manifest.json` 保存脱敏旧报告形状。若 `master` 无版本化的报告样本，按其 `analyzeVideo` 输出字段建立等价合成夹具，并明确其为合成数据。
- **接口**　实现 [媒体工具与帧分析](../modules/media.md#媒体工具与帧分析) 和公开契约中的 `MediaEngine::run_tool`、`MediaToolOutput` 组装和 `MediaToolProgress` 推进。M3 使用 M1 定义的固定参数类型及输入包装器。
- **步骤**
  1. 在 `tools.rs` 穷举 `MediaTool`，先验证源、范围、第二输入、产物目标和取消。根据请求生成固定参数与暂存文件名，使用独占创建，任何异常终止后交还目录清理权。
  2. `scene_detection.rs` 在低分辨率逐帧 VFR PTS 上实现旧分镜检测与实际采样，流式丢弃已处理样本；`tools.rs` 只导出勾选产物，组装旧格式清单和类型化报告。
  3. 每个产物单独验证大小和类型，再一次性返回报告与结果清单。取消、超限、进程失效或漏产物不返回部分成功。原视频、原音轨或字幕永不就地覆盖。
- **注意事项与陷阱**　颜色、时间和路径只来自经验证的参数。字幕校时读写 SRT/VTT 数据，不执行 shell 或用户给定滤镜。产物分组、画布写入、付费重拍、AI 描述和文件转写由 app 装配，媒体工具本身不调用供应商、不改动项目。
- **日志**　记录任务类型、阶段、产物数、耗时、退出码与稳定错误码。不记字幕、报告正文、FFmpeg 原始日志或文件路径。
- **i18n**　无业务文案。UI-22 映射 `media.probing`、`media.analyzing`、`media.exporting` 与 `media.transcoding`，以及无效参数、解码和编码错误。
- **测试**　`tools.rs` 使用合成输入验证当前/首/尾帧、抽音、拆分、裁剪、变速、调色、校时、分镜与多产物报告。覆盖类型/范围拒绝、旧报告字节字段兼容、只有音轨请求、丢失音轨、取消、输出限额与原数据未覆盖。
- **完成条件**　`cargo test -p media --test tools --locked` 成功，包含本地真实 FFmpeg 执行与可重复输出断言。

### M4 白模预演视频编码

- **目的**　为 [TrumanMap 视频导出](../modules/trumanmap.md#导出) 提供可验证的逐帧 MP4 编码接口。
- **前置**　M1，复用验证过的 FFmpeg 进程包装及探测。读取 `master:packages/nodes/trumanMap/src/exportRender.ts` 的 `previsFps` 和 `renderProgramVideos`，以及 `master:packages/nodes/trumanMap/src/cameraDocument.ts` 的 `getFilmSize`，保留 24 fps、画幅、长边与偶数尺寸。
- **文件**　填充 `crates/media/src/video_export.rs`，创建 `crates/media/tests/video_export.rs`。
- **接口**　实现 [预演视频编码](../modules/media.md#白模预演视频编码) 的 `MediaEngine::encode_rgba_video`，通过 `RgbaVideoFrames` 逐帧消费，返回一个 `MediaArtifact`。
- **步骤**
  1. 在 `video_export.rs` 校验画幅、独占暂存目录与取消。编码器固定使用原始 RGBA 输入、24 fps、H.264、`yuv420p` 与 `faststart`，且输出不含音轨。
  2. 逐帧校验序号与长度，只在当前帧已写入后读取下一帧。在有界时间内等待干净终态和编码器成功退出，再用 FFprobe 校验产物帧率、帧数和尺寸。
  3. 取消或失败时关闭管道并终止进程树；调用方收尾清理目录。只在校验通过后返回暂存文件。
- **注意事项与陷阱**　EOF 必须经适配器确认是成功终态。竖屏和 4:3 不能套用固定 1920×1080 序列。只接收合成后的像素，无外部文件或网络输入。
- **日志**　记录尺寸、帧数、时长和错误码；不记录任一帧像素或文件路径。
- **i18n**　复用媒体缺失 FFmpeg、编码失败、超限、取消等稳定码，由 UI-25 映射。
- **测试**　用有界假帧源和本地 FFmpeg 导出短序列，校验 MP4、24 fps、尺寸、帧数与顺序。覆盖源提前断开、帧号跳跃、非法像素长度、空序列和取消。
- **完成条件**　`cargo test -p media --test video_export --locked` 成功，测试实际运行 FFmpeg。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p media --locked
cargo clippy -p media --all-targets --locked -- --deny warnings
cargo test -p media --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

全部命令成功。元数据确认工作区直接依赖只包含 `types` 和 `logging`。逐项核对探测、预览、播放、工具调用、错误和取消的契约。有媒体端到端产物和旧报告读写证据；真实窗口、音频设备与平台进程树另以三平台运行记录证明。所有跨层发布和画布撤销在 app 与 UI 集成测试验证。
