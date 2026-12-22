# `media`

> Priority: P2　Owning agent: unassigned　Type: business crate　Location: `crates/media/`

## Responsibilities

"Processing" of local media, excluding generation (in `providers`) and AI inference (in `local-models`). Inputs and outputs are bytes, file paths (authorized paths provided by `app`) or values, and it **does not decide where results are stored**.

- **Probing**: read the format, dimensions, duration, frame rate and codec information of images, videos and audio.
- **Preview and thumbnails**: generate compatible previews (video to H.264/AAC MP4, images to PNG, audio to MP3), thumbnails, first frames and waveform data.
- **Transcoding and export**: transcode, trim, concatenate and export by parameter, with independent progress, cancellation and result per task.
- **Playback**: decode audio and video frames and audio samples, provide presentable frames and playable audio streams to `ui`, with synchronization and seeking.
- **Recording**: microphone capture, level metering, saving as WAV.
- **Audio processing**: WAV trimming, resampling, encoding to MP3; PCM to WAV.
- **FFmpeg management**: detect system or downloaded versions, download and install (with progress and verification), status queries.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `apps/server/src/utils/media/preview.ts` | Compatible preview: at most 2 conversions in parallel per process, waiting at most 2 minutes, cancelling dequeues immediately; total limit 120 seconds; input accepts only self-contained media, forbidding playlists, image sequences and network protocols (`-protocol_whitelist file`), using a format allowlist; MOV additionally forbids external track references; output cap 100 MB, reaching the cap counts as failure rather than returning a truncated result; video to H.264 (`preset fast`, `crf 18`, even dimensions, `yuv420p`) with AAC 192k stereo and `faststart`; images take the first frame to PNG (optionally limiting maximum pixels); audio to MP3 192k 48kHz stereo; metadata stripped; `mkdtemp` temporary directory, confirming the directory really is under the system temporary directory before cleanup | All the limits and parameters above (they are safety and compatibility agreements); error classification: unsupported format 422, over limit 413, timeout 504 | `Bun.spawn`, HTTP status codes (changed to error codes) |
| `apps/server/src/utils/media/audioProcessor.ts` | Audio conversion: accepts WAV only, converts to WAV or MP3; trim start and end seconds, sample rate, bit rate (default 128); maximum length estimated as 48kHz stereo 30 minutes to guard against malformed WAV headers | Parameter semantics, the 30-minute estimated cap | `wavefile`, `lamejs` |
| `apps/server/src/utils/ffmpeg/index.ts`, `routes/ffmpeg/` (`cancel`, `download`, `events`, `execute`, `progress`, `status`), `packages/ffmpeg/src/` | FFmpeg management: modes `auto/download/system`; download states `idle/downloading/verifying/installing/completed/error/cancelled` (`received`, `total`); platform targets `<platform>-<arch>`, Windows ARM64 reuses x64; `ffmpeg` and `ffprobe` status and versions; execution, cancellation, progress, event stream | Modes and state machine; download verification and cancellation; platform table | Browser-side FFmpeg (`browserTypes`, `remote`, `workerClient`), HTTP route shells |
| `packages/nodeShared/src/mediaPreview.ts`, `mediaCommands.ts`, `mediaTools.ts`, `pcmPreview.ts` | Node-side preview and "media tools" (`MediaTool`, `ToolField`, `MediaToolContext`, `MediaToolRunner`): wrapping FFmpeg commands as configurable tools; PCM formats `u8`, `s16le`, `s24le`, `s32le`, `f32le` plus big-endian; PCM to WAV (u8/s16le wrapped directly, the rest reduced to 16-bit) | Tool fields and result shapes (the `ui` tool panel depends on them); the PCM format table | Vue composables |
| `packages/nodes/audioNode/`, `videoNode/`, `imageNode/` (`texturePixels.ts`, `upscaleTiles.ts`, `imageCanvas.ts` and others) | Media algorithms inside nodes: tiled scaling, texture pixels, canvas compositing | The input and output and tiling rules of the algorithms; parts related to model inference go to `local-models` | Parts coupled to Vue components |
| `apps/web/src/components/videoPlayer.vue`, `packages/nodes/videoNode/src/components/videoPlayer.vue` | Player behavior: play, pause, seek, volume, speed, mute | The behavior list (audio/video sync after seeking, looping, end events) | Rendering, which belongs to `ui` |
| `packages/nodes/audioNode/src/audioWaveform.ts`, `components/audioPlayer.vue` | `getWaveformPeaks`, `toggleMute`, `setVolume` | Per-channel peak merging by interval, mute preserving volume, progress and keyboard operations | Browser audio decoding |
| `packages/nodes/videoNode/src/components/videoActions.vue`, `videoPicture.ts`, `videoProductionTools.ts` | `run`, `createVideoChild`, `adjust-video` of `runPicture`, `alignSubtitleTiming` of `runProductionTool` | Derived nodes and source edges, audio extraction, splitting, trimming, color adjustment ranges, single/dual anchor timing correction and WebVTT output | Vue Flow and browser FFmpeg |
| `packages/nodes/frameAnalysisNode/src/videoAnalysis.ts`, `sceneDetector.ts`, `resultNodes.ts` | `analyzeVideo`, `createSceneDetector`, `useResultNodes` | Real frame PTS, adaptive/content detection, storyboard sampling, artifact naming and grouping; AI descriptions are provided by `app` calling providers | Temporary segmented RGB files, browser FFmpeg and Vue Flow |
| `packages/asr/` | Browser-native speech recognition | **Not migrated**: a WebView capability with no native equivalent; speech-to-text moves to Whisper in `local-models` | All |

## Boundaries (what this does not do)

- **Does not call provider APIs** and does not do AI inference; denoising, vocal separation, matting, frame interpolation and upscaling go to `local-models`.
- **Does not decide storage locations**: it does not write workspace files; output goes to a temporary location specified by `app` or is returned as bytes, and `workspace` then writes it to disk.
- **Does not render**: decoded frames are handed to `ui` (`ui` uploads GPU textures); playback controls are in `ui`.
- **Does not manage the asset directory** (`workspace`'s responsibility).
- **Does not depend on** any business crate other than `types` and `logging`.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Decoding, transcoding, probing | `ffmpeg` / `ffprobe` child processes in the first phase | Probing, preview and export keep the legacy command constraints. Conditions for choosing in-process bindings are in [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection) |
| Audio I/O | `cpal 0.18.2` (recording, output), `symphonia` (decoding), `rubato` (resampling), `hound` (WAV), `mp3lame-encoder` or MP3 encoding through FFmpeg | Prefer the pure Rust path |
| Images | `image`, `fast_image_resize`, `imageproc`, `png 0.18` | Thumbnails, tiled scaling; `png` encodes extracted BGRA frames as RGBA PNG without pulling the full `image` decoder surface |
| Async and processes | `tokio` (`process`), `process-wrap 11.0.0`, `crossbeam-queue 0.3.14` | Reuse the locked process wrapper and the allocation-free bounded queue. Job Objects on Windows, process groups on Unix |
| Download and verification | `reqwest`, `sha2` | FFmpeg download |
| Temporary directories | `tempfile` | |

CPAL 0.18.2 is Apache-2.0, requires Rust 1.85 or later, and uses macOS CoreAudio, Windows WASAPI and Linux ALSA as default backends. Linux builds need the ALSA development package `libasound2-dev` or the distribution equivalent. [CPAL 0.18.2](https://docs.rs/crate/cpal/0.18.2)

The license of the FFmpeg executable is checked against the configuration and codecs of the specific build. Channels keep `auto/download/system`; releases must record the build source, verification, license and third-party notices. [FFmpeg license notes](https://ffmpeg.org/legal.html)

## Design

### Task model

Long operations use one `TaskId`, a `types::TaskEvent` event stream and a cancellation token passed by the caller. Scheduling rules follow.

- **Global concurrency caps**: at most 2 preview conversions at once; other transcodes are limited by CPU core count; cancelling while queued dequeues immediately without occupying an FFmpeg process or temporary disk.
- **Child processes**: commands are started from argument arrays (not through a shell) and do not inherit environment variables such as `FFREPORT`; cancellation terminates the whole process tree and waits for pipes to close.
- **Temporary files**: `app` provides, through `workspace`, an exclusive temporary directory and cleanup handle per task, with Unix permissions 0700 and Windows restricted to the current user. The child stages files there, and after finishing only files created by this task are cleaned up.
- **Output limits**: output exceeding the cap counts as failure and no truncated result is returned.

### Playback

Extends the `PlaybackBackend::extract` data contract for [semantic references](project-model.md#media-facts): it provides the backend timetable, first/last/time/index extraction by displayed frame and materialization of audio and video ranges. Probing, extraction and cancellation all run on restricted worker threads; return a verifiable actual presentation time or a typed error. `app` owns the cache, the source digest and project writes.

`MediaConfig` accepts a private staging root created by `app`. Tool runs use only authorized system FFmpeg / ffprobe, with a configurable absolute path; when not configured, they are resolved on the system search path, and a missing binary returns `media.ffmpeg_missing`. Compatible previews and byte inputs use an exclusive subdirectory in the private staging root; user projects provided by the host are owned by `workspace`, and FFmpeg does not use their original paths.

The player accepts a local input authorized by `app` and stable for the session. It starts paused and decodes the first presentable frame. Video is scaled by aspect ratio to the size caps in `PlayerOptions`, default 1920×1080, with width and height both at most 1920 and total pixels at most 1920×1080. Frames are tightly packed RGBA8; validate `width * height * 4`, the caps and the byte length with checked multiplication first. Frames are held as immutable shared bytes; `shared_rgba` clones the shared reference without copying pixels. Audio-only sources produce no image frames.

- Probe with safe FFmpeg input parameters and select the actual video stream (excluding attached covers) and the first audio stream. Video output goes through an RGB(A) raw frame pipe, with the fixed filter `showinfo=checksum=0` reporting frame number, dimensions and PTS on stderr, and `-fps_mode passthrough` preserving variable frame rate. Pair timestamps with complete frames by sequence number, normalize the audio and video clocks using the same media time origin, and preserve the stream start offset. Lost pairs, dynamically abnormal dimensions, invalid or backward timestamps, or partial frames stop playback and report `media.decode_failed`. The timestamp and frame matching queues hold at most two items each; on overflow, reading pauses under cancellation-aware flow control so that the stderr parsing channel does not build up work on the UI; unstructured diagnostics keep only the last 2000 characters after redaction.
- FFmpeg outputs a fixed PCM format, resampled on the decode side according to the CPAL device configuration, with an audio queue capacity of at most 250 ms. The callback takes only samples from pre-allocated queues, applies volume changes or mute, and outputs silence when supply is insufficient. Playback progress is driven by the number of media samples played and the audio callback clock; the media clock pauses on underrun. Video follows the audio clock: frames ahead of playback wait until their time, and late frames use only the latest presentable frame. Without an audio track a monotonic clock is used. With no output device, sources with audio return `media.device_unavailable`; muted video still plays.
- Playback rate accepts finite values from 0.5 to 2.0, and audio played in real time uses FFmpeg `atempo` to preserve pitch; a rate change rebuilds the synchronization queue from the current position. Volume accepts finite values from 0 to 1, and mute is stored separately. A seek immediately allocates a monotonically increasing generation and returns it through `Player::seek`; when closed it returns `None`. Consecutive requests coalesce into the latest generation, cancelling and waiting for the old pipeline to exit before decoding from a keyframe to the target. Video publishes only the first frame at or after the target. Frames or audio from an older generation must not enter the new queue. Background rate changes and looping can also advance the generation, and the receiver treats the requested generation as the minimum acceptable snapshot value. Playback end freezes time and picture; with looping enabled it returns to the start using the same seek rules.
- Playback state and the latest frame use single-value notifications, coalescing when a subscriber is slow so intermediate states do not pile up. The state notification sequence increases with updates, and repeated occurrences of the same frame keep the frame number; pausing only decodes for a seek or the first frame, and production stops once the target is reached. Closing, cancelling or dropping the player requests a stop, releases child processes, device-bound queues and controlled files, and finally confirms `Closed` once. Only `Player` holds the background session; subscribers can observe the terminal state but must not keep the session alive.
- When the current player encounters decoding incompatibility, `app` may start one bounded compatible preview and replace the source, reusing [master's conversion limits](#master-reference). Missing FFmpeg, cancellation, over-limit, or a format or source rejected by policy returns the corresponding error directly, and retrying through another path to bypass policy is forbidden.
- Waveforms are computed independently and asynchronously. Take the absolute peak of all channels over `bars` equal-duration intervals, normalized to 0–1; the UI requests 128 buckets by default and 1–512 is allowed. With no valid duration, no audio track or no finite samples, return a stable error and do not publish an empty success result. Consume small PCM chunks in a streaming way and do not read the complete audio into memory.

### Media tools and frame analysis

Tool requests contain typed parameters only. Port UI-22's current/first/last frame capture, audio extraction, audio/video splitting, audio/video trimming and speed change, video color adjustment, subtitle timing correction and frame analysis. Capture at a position uses the media time of the currently displayed frame, and the tool re-decodes and writes out the image. The first frame and last frame use [the project model's displayed frame definition](project-model.md#semantic-rules). Select the frames actually presented by display order and edit list, keep displayed black and duplicate frames, and exclude pre-roll, trimmed samples and buffered frames after playback; VFR is located by the actual timetable. Trimming requires `start < end <= duration`, and audio can concatenate selected ranges in the given order and output WAV. Export speed changes keep the 0.1–4.0 range, combining FFmpeg `atempo` as needed; the real-time playback rate is not affected by export settings. Frame capture outputs `frame.png`, audio extraction and splitting use `audio.mp3` and `video.mp4` respectively. Color adjustment preserves `adjust-video`'s brightness −1–1, contrast and saturation 0–3, temperature −1–1, sharpness 0–3. All floating-point parameters must be finite. Subtitle timing correction accepts only SRT/WebVTT up to 8 MiB, applies single-anchor shift or dual-anchor linear correction, trims to the valid video duration and exports WebVTT. Subtitle text is never passed to the filter interpreter.

Frame analysis input is `adaptive` / `content`, a threshold, a minimum storyboard duration and image/clip/audio checkboxes. The default adaptive threshold is 3, and switching to content defaults to 27; the threshold is 0 < x ≤ 255, the minimum duration is 0–60 seconds with a default of 0.6 seconds. At least one item must be checked. Detect storyboards with `createSceneDetector`'s streaming algorithm on RGB scaled to a 256 px longest edge, preserving the legacy sampling rules, start and end, order and `sceneManifest.json` structure. For storyboards with real frames, select three actual frame PTS values at 10% / 50% / 90% per the legacy behavior and deduplicate them; exported media produce `shotNNN.jpg`, `shotNNN.mp4` and `originalAudio.mp3` per the checked items. Key frames take the nearest valid frame no later than the storyboard midpoint, and clips are re-encoded at actual frame boundaries. With audio only, no picture detection runs; when audio is requested but the source has no audio track, keep the available picture artifacts and a stable missing-track marker, and if there are no artifacts at all return `media.unsupported_format`.

Tools confine artifacts to an exclusive empty staging directory provided by `app`, with a total size of 512 MiB, a maximum single run of 30 minutes, and analysis of at most 4096 storyboards and 1,000,000 frame timestamps. When size, count or time reaches a cap the whole run fails, and truncated files or reports cannot be returned as success. A successful result carries only single-level relative file names, media roles and the report; `app` re-verifies artifacts and handles publication, grouping, edge creation, undo and cleanup. Clip retakes build already-connected video generation nodes and are not part of the FFmpeg tool; file transcription goes through `local-models`, and AI storyboard descriptions are orchestrated by `app` through providers and must read and send samples and focus prompts only when the user triggers them. FFmpeg may use a configured system version, and the player and tools do not depend on UI-24's installation page.

### Previz video encoding

`app` hands the previz RGBA8 frame stream of the selected aspect ratio to `MediaEngine::encode_rgba_video`. Width and height must be positive even numbers, the longest edge must be 1280 or 1920, total pixels must not exceed 1920×1440, covering landscape, portrait and 4:3. Each frame's dimensions and `width * height * 4` must agree, and frame numbers increase consecutively from 0. The encoder writes each frame to FFmpeg stdin and does not read the next frame until the current one is written; the producer must explicitly send a successful terminal state, and a broken stream is not a normal end. Cancellation, dropped or missing frames, a failed pipe write or an encoding limit terminates the whole process tree and returns an error.

Encoding uses a 24 fps H.264 `yuv420p` `faststart` MP4 with no audio track, written exclusively to `previz.mp4` in a directory used only for this operation. Frame content and order are preserved; audio and opening titles are decided by the upstream rendering contract, and the encoder accepts only composited pixels. Encoding lasts at most 30 minutes and at most 43,200 frames, and the result must be smaller than 512 MiB. Success requires at least one frame, a successful FFmpeg exit, and FFprobe confirming that dimensions, frame count and frame rate match expectations; only typed staging artifacts are returned, and `app` publishes them.

### Recording

The `cpal` input stream writes into a bounded ring buffer, a background thread writes WAV (through a receiver provided by `app`, never writing to disk itself), and the callback thread does not allocate or block on locks. Levels are reported periodically through events.

### Probing

Read structured metadata with a bounded `ffprobe` child process and normalize it to `MediaInfo`. Probing and FFmpeg preview share the same input authorization and self-contained format restrictions, limiting runtime, memory and returned size.

## Contracts

### Provided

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

Semantic media facts use `MediaFacts`, `FrameSchedule`, `FrameSelector`, `FrameLocation`, `MediaTimeRange`, `MediaFactRequest`, `FrameExtractionRequest`, `ExtractedFrame`, `MediaFactsBackend` and `FakeMediaFactsBackend` from `media::contracts`. Exact clips and BGRA encoding add the following items; `ClipMaterializer`, the request, the result, the error and the fake live in `media::contracts`, and the FFmpeg implementation lives in `media::clip`.

```rust
pub trait ClipMaterializer: Send + Sync {
    fn materialize_clip(&self, request: &ClipMaterializationRequest, cancel: &CancellationToken) -> Result<MaterializedClip, ClipMaterializationError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClipMaterializationRequest { }
impl ClipMaterializationRequest {
    pub fn video(facts: &MediaFacts, path: PathBuf, revision: impl Into<String>, range: MediaTimeRange) -> Result<Self, FrameSelectionError>;
    pub fn audio(path: PathBuf, revision: impl Into<String>, range: MediaTimeRange) -> Self;
    pub fn path(&self) -> &Path;
    pub fn revision(&self) -> &str;
    pub fn range(&self) -> MediaTimeRange;
    pub fn content(&self) -> ClipContent;
    pub fn clip_start(&self) -> Duration;
    pub fn clip_end(&self) -> Duration;
    pub fn clip_duration(&self) -> Duration;
    pub fn last_frame_presentation(&self) -> Duration;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ClipContent {
    Video { first_frame: u64, frame_count: u64, has_audio: bool },
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MaterializedClip { }
impl MaterializedClip {
    pub fn new(bytes: Vec<u8>, mime_type: impl Into<String>, clip_start: Duration, clip_end: Duration, frame_count: u64) -> Result<Self, ClipMaterializationError>;
    pub fn bytes(&self) -> &[u8];
    pub fn into_bytes(self) -> Vec<u8>;
    pub fn mime_type(&self) -> &str;
    pub fn clip_start(&self) -> Duration;
    pub fn clip_end(&self) -> Duration;
    pub fn frame_count(&self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipMaterializationError {
    CapabilityUnavailable,
    InvalidRequest,
    Cancelled,
    InputUnavailable,
    DecodeFailed,
    EncodeFailed,
    ExactBoundaryUnavailable,
    MissingAudioTrack,
    TooLarge,
    TimedOut,
}
impl ClipMaterializationError {
    pub fn code(&self) -> types::ErrorCode;
}

#[derive(Clone, Debug)]
pub struct FfmpegClipMaterializer { }
impl FfmpegClipMaterializer {
    pub fn new(ffmpeg: PathBuf, ffprobe: PathBuf, staging_root: PathBuf) -> Self;
    pub fn from_system_path(staging_root: PathBuf) -> Result<Self, ClipMaterializationError>;
    pub fn ffmpeg_path(&self) -> &Path;
    pub fn ffprobe_path(&self) -> &Path;
    pub fn staging_root(&self) -> &Path;
}

pub struct FakeClipMaterializer { }
impl FakeClipMaterializer {
    pub fn new() -> Self;
    pub fn set_result(&self, path: PathBuf, clip: MaterializedClip);
    pub fn set_error(&self, path: PathBuf, error: ClipMaterializationError);
    pub fn requests(&self) -> Vec<ClipMaterializationRequest>;
}

impl BgraFrame {
    pub fn encode_png(&self) -> Result<Vec<u8>, PlaybackError>;
}
```

`ClipMaterializationRequest::video` takes the facts that already selected the display frame and derives the first frame index, the frame count and the exact clip bounds from `MediaFacts::frames_in_range`. A range that starts inside a displayed frame begins at that covering frame, and the end is exclusive by frame start. `audio` materializes exactly the requested half-open time range. `clip_start` and `clip_end` are the actual presentation bounds of the materialized clip, so they may extend beyond the requested range when a frame covers it. On macOS, `FrameLocation::media_time` is a position on the asset timeline after the edit list is applied, because AVFoundation seeks and extracts frames on that timeline. `revision` is the caller's source identity and is not interpreted by the materializer.

`ClipMaterializer::materialize_clip` returns bytes and never writes a user-visible file. The FFmpeg implementation re-encodes exactly the selected frames with `trim`/`setpts`, `-fps_mode passthrough` and no B-frames, so the frame times are exact even for readers that ignore MP4 edit lists. It cuts the audio track on FFmpeg's own timeline, counted from the start time ffprobe reports for the video stream, because platform decoders place the first frame of the same file at different times. It verifies the output frame count and timestamps against the request and returns `ExactBoundaryUnavailable` instead of returning a near match, so it never silently substitutes a constant frame rate or a nearby keyframe. Video output is H.264/AAC MP4 at the source aspect; audio output is 16-bit PCM WAV. The input path must already be an authorized staging path, and intermediate files live only in `staging_root` and are removed before returning. Cancellation terminates the child process and removes staging artifacts. A missing `ffmpeg` or `ffprobe` binary, or an unusable staging root, returns `CapabilityUnavailable` before any submission. The output cap is 512 MiB and a single request may run for at most 300 seconds. `FakeClipMaterializer` records every request and returns the scripted result, `CapabilityUnavailable` when none is set, or `Cancelled` before recording when the token is already cancelled.

`FrameExtractionRequest` accepts a maximum size of up to `MAX_FRAME_EDGE` (4096) pixels per side. The extracted frame has the display size of the video when that fits and is scaled down with its aspect ratio kept otherwise; it is never enlarged. The caller picks the maximum: `app` asks for the full limit when the frame goes to an image or video model and for 1024 pixels when a language model looks at it. Poster and scrub requests have their own limit of 1024 pixels per side.

The pixel values of standard-gamut video are decoded without a transfer-function conversion on every platform, as in the player and in exact clips, so a shot generated from a frame starts at the brightness where its source ended. On macOS, wide-gamut and HDR video is converted to sRGB. On Linux, extraction seeks one microsecond past the start of the frame, because the end of the previous frame can be rounded up to just past that start.

`BgraFrame::encode_png` writes an 8-bit RGBA PNG of the frame, converting BGRA byte order.

`MediaSource::Path` is used only for authorized files covered by the caller's lease. When starting a child process from a path, `app` must read the limited file content through a relative path with `Workspace::read_limited`, then write it exclusively into a task-private input snapshot. Input snapshots are at most 100 MiB, matching the application import cap; larger files already inside the project return `media.too_large`. `stat` on the original path followed by handing it to FFmpeg to reopen is forbidden. A second input using a file path follows the same path; `MediaSource::Bytes` still goes through the same format, dimension and size limits, using an exclusive input snapshot under the `MediaConfig` private root. Inputs use the original self-contained allowlist, `-protocol_whitelist file`, at most 32 streams, and MOV disables external references. The process has fixed argv, working directory and environment, and FFmpeg never touches workspace original paths, the network or operator-supplied filters. The input source lease must be held until all pipes exit.

`PlayerEvents::next` first returns the latest snapshot at subscription time, then returns only new snapshot sequence numbers; after the terminal state is delivered it returns `None`. A new seek clears the frame in the current snapshot, so subscribers can wait for the first frame of the new sequence before replacing the previous picture. Player controls are non-blocking; invalid floating-point control values keep the last valid value, and valid positions are clamped between 0 and the known duration. Invalid `PlayerOptions`, tool parameters, subtitles and detection settings return `media.invalid_input`. Fields persisted by the tool report match the legacy manifest, and relative paths are resolved and rewritten by `app`; existing reports are shown read-only in the UI, and unknown fields are preserved verbatim. `PlayerOptions::default()` uses the 1920×1080 preview limit; `FrameAnalysisOptions::default()` is equivalent to `FrameAnalysisOptions::new(SceneDetection::Adaptive)`. Progress codes `media.probing`, `media.analyzing`, `media.exporting` and `media.transcoding` record only the stage, and the real fraction is monotonic within 0–1 and reaches 1 on success. Storyboard output checks images, clips and audio by default, and `SceneDetection::Content` uses the corresponding threshold when selected through `FrameAnalysisOptions::new`.

`TranscodeJob` is described as data (input, output path or bytes, encoder, bit rate, trimming, filters) and **does not expose arbitrary command lines**; custom "media tools" are implemented through restricted parameter templates, with parameters validated against an allowlist, forbidding indirect I/O (`concat` lists, network protocols).

### Required ports

| Port | Implemented by | Purpose |
|---|---|---|
| `RecordingSink` | `app` | Receives recording data chunks; `app` writes them to disk through `workspace` |
| `OutputLocation` (allocated by `app` through `workspace`) | `app` | Private transcode staging location. The caller verifies artifacts and publishes them to the user target through `workspace` |

### Events and errors

`MediaError` (stable codes): `media.ffmpeg_missing` (`FfmpegRequired`, `ui` asks whether to download), `media.unsupported_format` (corresponds to 422), `media.too_large` (413), `media.timeout` (504), `media.invalid_input` (invalid tool request), `media.decode_failed`, `media.encode_failed`, `media.device_unavailable` (recording or playback device unavailable), `media.permission_denied` (microphone permission), `media.download_failed`, `media.checksum_mismatch`, `media.cancelled`. The progress `stage` is a stable stage code (`media.probing`, `media.transcoding`, `media.analyzing`, `media.exporting`, `downloading`, `verifying`, `installing`).

`ClipMaterializationError` uses the stable codes `media.clip_unavailable` (`CapabilityUnavailable`, `app` reports that exact clip materialization is unavailable before submitting), `media.clip_invalid_input`, `media.clip_cancelled`, `media.clip_input_unavailable`, `media.clip_decode_failed`, `media.clip_encode_failed`, `media.clip_exact_boundary_unavailable` (`ExactBoundaryUnavailable`), `media.clip_audio_missing`, `media.clip_too_large` and `media.clip_timeout`.

### Data formats

The module does not persist user data directly. `sceneManifest.json` is an existing frame analysis exchange artifact; publication keeps the legacy field names, relative references, duration unit (seconds) and unknown fields. The FFmpeg download directory and mode settings are provided and stored by `app` (settings live in `workspace`'s `settings.json`, keeping the legacy keys).

### Concurrency and threading

Tasks run on a background thread pool and do not block the calling thread; `Player` has an internal decode thread and audio callback thread, its public methods are thread-safe and non-blocking; `PlayerSnapshot::frame` borrows a shared pixel handle. The recording callback thread must not allocate or wait on locks.

### Stability

`MediaError`, `MediaSource` and the event stage codes are `#[non_exhaustive]`; new formats and tools do not change the contract.

## Requirements for other modules

- `ui` observes player state and frames through [app assembly](app.md). The audio/video clock is managed by `media`, and UI compositing and rendering follow the [UI specification](ui.md).
- `app` gives each task an output location and hands it to `workspace` for saving on success; on failure it cleans up temporary files.
- Logging: record format, dimensions, duration, elapsed time and exit code; never log file content or complete paths outside the workspace; keep only the last 2000 characters of FFmpeg stderr at `debug`.

## Acceptance and tests

The acceptance items follow. Run `cargo test -p media`, using small samples in `tests/fixtures/` (audio, video and images of a few KB, with generation scripts stored in fixtures):

- **Probing**: common containers and codecs; corrupt files return errors instead of panicking; malformed WAV headers claiming excessive length are rejected.
- **Preview**: one each of video, image and audio; output format, dimensions (even), metadata stripped; output over the cap returns `too_large` rather than being truncated; playlists, network protocols and MOV external references are rejected; more than 2 parallel requests queue, and cancelling while queued starts no process; timeout returns `timeout`.
- **Transcoding and export**: parameter mapping; monotonic progress; cancellation terminates the whole process tree with no leftover processes or temporary files (checked with a process list).
- **Audio**: WAV trimming, resampling, MP3 encoding; output duration and sample rate match master for the same input (sample-level differences allowed); PCM in each format converted to WAV.
- **Playback**: in a small sample with variable frame spacing and a start offset, the first valid frame after seeking to the target, with audio/video alignment error no greater than the larger of one frame interval or 40 ms. The virtual clock covers unavailable headphones, audio-only, video-only, playback end, pause, rapid double seek, rate change and looping. Subscription coalescing keeps only the last frame, and after closing, pipes and leases return to zero.
- **Encode/decode loop**: the previz stream produces an ordered 24 fps MP4; portrait and 4:3 dimensions are supported, and broken streams, skipped sequence numbers, invalid byte counts and cancellation return no valid file.
- **Tools and frame analysis**: safe argv, trim/color adjustment bounds, waveform peaks, dual-anchor timing correction, VFR storyboard key frames, edit-list boundaries, displayed black or duplicate end frames, and manifest compatibility; batch cancellation, over-limit, invalid parameters and failures publish no artifacts.
- **Recording**: use a virtual device or playback source; the callback thread does not allocate (with `assert_no_alloc` or a self-check); data is complete after stopping.
- **FFmpeg management**: states for modes `auto/download/system`; download progress, cancellation, verification failure and installation failure (with a local fake server and fake packages).
- **Security**: commands do not go through a shell; paths with spaces and special characters; environment variable filtering; `TranscodeJob` cannot inject parameters.
- **Preview performance thresholds**: on all three platforms, use the same material to measure first-frame latency when dragging to seek, audio/video drift during long playback, dropped frames with multiple nodes previewing at once, CPU and peak memory. Judge against the §1.2 baseline, and compare bindings for the same cases only when the child-process path has a clear gap.
- **Platforms**: Windows child process tree termination and path encoding; macOS microphone permission; Linux audio backends; these require manual or CI verification on the corresponding platform.
- **Performance**: 1080p video seek latency, thumbnail throughput and CPU usage during playback (against the metrics in `MIGRATION_PLAN.md` §1).

The implementation and acceptance commands required by UI-22 are in the [media task specification](../../migration/tasks/media.md).

## Open questions

- **FFmpeg distribution** (owner-only decision): determine the FFmpeg builds that may be bundled with the release, and their licenses, per release channel, or keep system lookup and download.
- **Optional optimization**: when the child-process baseline misses seek, synchronization or multi-node targets, compare hardware decoding and binding performance, process isolation and distribution cost.
- **MP3 encoder**: `mp3lame-encoder` (LAME, LGPL) or through FFmpeg.
- **Recording format and sample rate**: the parameters of legacy browser recording; native defaults.
- **Parameter templates for "media tools"**: the field ranges and safety boundaries allowed by the legacy `MediaTool` need to be determined after reading `mediaTools.ts` and `routes/ffmpeg/execute.ts`.
- **Speech recognition**: the legacy `@openflow/asr` depends on the browser; whether the native version provides real-time microphone recognition (requiring streaming Whisper) or only file transcription.
