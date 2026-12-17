# In-app media playback

Use this contract to implement native playback and extraction for local video and audio. [Media Presentation](../design/MEDIA.md) owns the visible behavior, [Component Interfaces](../design/COMPONENTS.md#videoplayer-waveform-audioplayer-miniplayer) owns the component builders, and [Design Language](../design/DESIGN_LANGUAGE.md#decided) decisions 13, 14 and 19 select native in-app playback.

## Ownership

`media::playback` owns the backend interface, session arbitration, fake, platform workers, clocks and extraction. It depends on the platform bindings and has no GPUI dependency. One backend instance and its one playback slot belong to the app. `app` re-exports the interface as `app::playback` so the UI retains its leaf dependency rule. `AppHandle` resolves project files, provides reveal and external-open actions, and routes project cache I/O through the workspace. `ui::design::media::playback` owns the GPUI `PlaybackState` global, its observed entity, the foreground event bridge, the frame adapter and the mapping from playback sources to project and view origins. Views own input focus and presentation. Routes and components share the same global and backend instance.

Accept only local sources resolved by the application, including attachment paths already authorized for reading. Open a fresh validated source on retry and compare file identity, size and modification time on the worker at open, during playback, when resuming and before publishing extraction results. The UI also reacts to successful app deletions, relevant `AppEvent::ExternalChange` and `AppEvent::ProjectChanged` events. Revocation drops frames and stops playback even if a decoder still has an unlinked file open. Playability depends on the installed native codecs. For attachment compatibility, preserve the inline preview controls of `master:apps/web/src/components/agent/mentionContent.vue` without requiring a project migration.

## Rust contract

The following declarations belong in `crates/media/src/playback.rs` except for the platform-owned `MacVideoSurface`. Metadata and frame times are relative to the start of the selected media timeline. `VideoMetadata.size` is the oriented display size in pixels and `frame_rate` is a nominal frame rate, if known. The track structs carry codec names for metadata display and diagnostics. `None` represents unavailable metadata. File size and modified time shown in the information panel come from the application asset record. `BgraFrame` uses tightly packed, top-down, opaque BGRA8 bytes. The constructor checks positive dimensions, checked multiplication and exact length. The image can be consumed without a second copy.

```rust
use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtractionId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelSize(pub u32, pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Playing,
    Paused,
    Ended,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackRate {
    Half,
    #[default]
    Normal,
    OneAndHalf,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekMode {
    Keyframe,
    Accurate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStep {
    Previous,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackError {
    UnsupportedCodec,
    MissingPlugin,
    FileMissing,
    FileChanged,
    PermissionDenied,
    CorruptMedia,
    DeviceLost,
    OutputUnavailable,
    RateUnavailable,
    TimedOut,
    InvalidRequest,
    Busy,
    Cancelled,
    BackendUnavailable,
    Interrupted,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct VideoMetadata {
    pub size: Option<PixelSize>,
    pub frame_rate: Option<f64>,
    pub codec: Option<String>,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AudioMetadata {
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub codec: Option<String>,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PlaybackMetadata {
    pub duration: Option<Duration>,
    pub video: Option<VideoMetadata>,
    pub audio: Option<AudioMetadata>,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub revision: u64,
    pub position: Duration,
    pub metadata: Option<Arc<PlaybackMetadata>>,
    pub rate: PlaybackRate,
    pub volume: f32,
    pub muted: bool,
    pub looping: bool,
    pub buffering: bool,
    pub error: Option<PlaybackError>,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct OpenRequest {
    pub path: PathBuf,
    pub video_size: Option<PixelSize>,
    pub muted: bool,
    pub looping: bool,
}

pub struct BgraFrame {
    size: PixelSize,
    bytes: Vec<u8>,
}

impl BgraFrame {
    pub fn new(size: PixelSize, bytes: Vec<u8>) -> Result<Self, PlaybackError> {
        let PixelSize(width, height) = size;
        let length = usize::try_from(width).ok()
            .and_then(|width| width.checked_mul(usize::try_from(height).ok()?))
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0 || height == 0 || length != Some(bytes.len()) {
            return Err(PlaybackError::InvalidRequest);
        }
        Ok(Self { size, bytes })
    }

    pub fn into_parts(self) -> (PixelSize, Vec<u8>) {
        (self.size, self.bytes)
    }
}

#[cfg(target_os = "macos")]
pub use self::macos::MacVideoSurface;

pub enum VideoPixels {
    Bgra(BgraFrame),
    #[cfg(target_os = "macos")]
    MacSurface(MacVideoSurface),
}

#[derive(Clone, Debug)]
pub enum ExtractionRequest {
    Metadata,
    Poster { max_size: PixelSize },
    ScrubFrames { count: u16, max_size: PixelSize },
    Waveform { bins: u16 },
}

pub enum ExtractionResult {
    Metadata(PlaybackMetadata),
    Poster(Duration, BgraFrame),
    ScrubFrames(Vec<(Duration, BgraFrame)>),
    Waveform(Arc<[f32]>),
}

pub enum PlaybackEvent {
    State(SessionId, PlaybackSnapshot),
    Frame { session: SessionId, revision: u64, pts: Duration, pixels: VideoPixels },
    Seeked { session: SessionId, revision: u64, position: Duration },
    SeekFailed { session: SessionId, revision: u64, error: PlaybackError },
    CommandFailed(SessionId, PlaybackError),
    Closed(SessionId),
    Extracted(ExtractionId, Result<ExtractionResult, PlaybackError>),
}

pub type PlaybackEventSink = Arc<dyn Fn(PlaybackEvent) + Send + Sync>;

pub trait PlaybackBackend: Send + Sync {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError>;
    fn play(&self, session: SessionId) -> Result<(), PlaybackError>;
    fn pause(&self, session: SessionId) -> Result<(), PlaybackError>;
    fn seek(&self, session: SessionId, revision: u64, time: Duration, mode: SeekMode)
        -> Result<(), PlaybackError>;
    fn step(&self, session: SessionId, revision: u64, step: FrameStep)
        -> Result<(), PlaybackError>;
    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError>;
    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError>;
    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError>;
    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError>;
    fn set_video_size(&self, session: SessionId, size: Option<PixelSize>)
        -> Result<(), PlaybackError>;
    fn close(&self, session: SessionId);
    fn extract(&self, id: ExtractionId, path: PathBuf, request: ExtractionRequest)
        -> Result<(), PlaybackError>;
    fn cancel_extraction(&self, id: ExtractionId);
}

pub enum PlaybackWork {
    Open(SessionId, OpenRequest),
    Close(SessionId),
}
```

`pub fn native_backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError>` dispatches to `pub(super) fn backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError>` in the current platform module: `playback/macos.rs`, `playback/linux.rs` or `playback/windows.rs`, declared from `playback.rs`. The factory runs off the GPUI thread. For other targets or a platform stub, return `BackendUnavailable`. Per-call `Ok(())` means accepted for processing. Report a terminal session failure in `State(Error)` and ordinary command rejection in `CommandFailed` while preserving the live session. `close` and `cancel_extraction` are idempotent and use control signals that can supersede queued work. `None` video size suspends video frame output. The extraction path is independent of the playback slot.

Implement `PlaybackArbiter` as a foreground-owned struct with private slot and pending request. Exact methods are `pub fn request(&mut self, session: SessionId, request: OpenRequest) -> Option<PlaybackWork>`, `pub fn closed(&mut self, session: SessionId) -> Option<PlaybackWork>`, `pub fn release(&mut self, session: SessionId) -> Option<PlaybackWork>` and `pub fn accepts(&self, session: SessionId) -> bool`. `Default` starts empty. Request in an empty slot returns `Open`. Request with an existing session invalidates that session immediately for display, replaces the pending request and returns `Close` once. Requests while closing only replace the pending request. Matching `closed` returns the newest pending `Open`, if any. `release` clears a matching pending request or starts closing a matching live session. Duplicate or stale acknowledgements do nothing. A synchronous rejected `Open` runs the same slot cleanup as `closed`. Allocate strictly increasing session IDs at the global. The worker also rejects `open` with `Busy` while its previous session is live or tearing down. `Closed` is the acknowledgement that listeners, decoder and audio output for that session are released. Error retains the slot until close, even after a failed partial open. Teardown precedes starting any replacement audio or video.

## State and fake backend

`Idle` is the empty UI state. A request emits `Loading`, then `Ready` with metadata after native readiness, or `Error`. An initial video preroll, completed seek or frame step may deliver one frame outside `Playing`. `play` from `Ready` or `Paused` enters `Playing`; play while `Playing` and pause while `Paused` are accepted without emitting a state. Pause freezes position and cancels the frame producer. EOS emits `Ended` and holds the final frame and duration. Play from `Ended` restarts at zero. Loop wraps the position modulo a positive duration and stays `Playing`. Backend position samples follow the same clock as the frame selection. Buffering keeps the prior frame and holds the position until the clock advances. Close releases resources and returns the UI to `Idle`. Initial rate is normal and initial volume is 1.0. Volume accepts finite values and clamps to 0–1. Effective mute during scrubbing is independent of remembered volume and mute.

`FakePlaybackBackend` implements the trait and exposes the following method signatures. Each call applies its deterministic work synchronously, emits outside its lock, and permits callbacks to run before the call returns. Use the same arbiter and event bridge in UI tests as in production. The fake has no thread, timer, file access or platform dependency. Rejected native or fake commands emit the requested session ID when rejected asynchronously. For asynchronous seek/step rejection, use a `SeekFailed` event with the request revision so the UI can finish or cancel the drag and restore its effective mute state.

```rust
impl FakePlaybackBackend {
    pub fn new(sink: PlaybackEventSink) -> Self;
    pub fn complete_open(&self, session: SessionId, result: Result<PlaybackMetadata, PlaybackError>);
    pub fn advance(&self, elapsed: Duration);
    pub fn fail(&self, session: SessionId, error: PlaybackError);
    pub fn complete_extraction(&self, id: ExtractionId, result: Result<ExtractionResult, PlaybackError>);
}
```

| Input | Fake behavior |
| --- | --- |
| `open` / `complete_open` | Enter `Loading`. Accept completion only for the matching loading session. On success emit `Ready`, then the first 2 × 2 opaque blue BGRA frame at zero for visible video. On failure emit `Error`. A second open while the slot is occupied returns `Busy`. |
| `play` / `pause` / `advance` | Only `Playing` consumes elapsed time. Multiply elapsed by applied rate. Use one 40 ms frame period and publish only the newest crossed PTS per advance. On EOS clamp to duration and end, or wrap modulo a positive duration while looping. Zero duration ends. Audio-only emits state without frames. |
| `seek` / `step` | Clamp to zero and known duration. For keyframes floor the clamped position to the whole second. For accurate seek keep the clamped position. Step uses adjacent 40 ms PTS, clamps, emits the paused state before `Seeked` and then one visible video frame tagged with the request revision. Ignore stale revisions and completions from closed sessions. |
| `close` / `fail` | Close emits `Closed` once for the owned slot. Failure stops output, enters `Error` and permits close; a repeated failure while in `Error` emits nothing. |
| `extract` / `cancel_extraction` | Enforce the production count and size limits. Hold up to one active request and 16 waiting requests. Completion is injected by ID and advances the queue. Cancellation removes a queued job or releases the active slot and emits `Cancelled` once. Late completions do nothing. |

## Workers, clocks and seeking

Native handles are created, used and destroyed on the backend's serial playback worker and its documented native callback queues. Extraction has one separate serial worker and at most one running decode plus 16 queued requests app-wide. Platform callbacks publish lightweight events and return promptly. Use bounded command storage. Coalesce superseded seek, resize and gain updates, preserve final accurate seek and transport intent, and give close priority. Native operations, file checks, joins, pipeline shutdown, frame conversion and sample reads run off the GPUI thread. Drop signals worker shutdown. Application teardown never joins a native worker from the foreground.

The audio renderer is the clock master when audio exists, including muted playback. Keep the native audio renderer clocked and silence it with gain or mute. For silent video use the stack's monotonic presentation clock. Select the newest due video frame by presentation timestamps. Hold the displayed frame when the next PTS is in the future and discard stale/superseded frames. Never accumulate a frame FIFO to catch up. Position and video PTS use the same normalized media-time origin. Only the media stack applies rate changes and reanchors its clock. Rate changes preserve the current position and pitch where the native stack supports it. Query or observe failure to apply a rate and retain the previous rate if rejected.

During drag, capture the pre-drag play intent, silence and pause the transport, and coalesce fast seeks to the nearest native sync point. Release issues one accurate seek, flushes preroll from the previous position, and restores remembered sound and transport after the latest `Seeked`. Cancel restores the original position and intent. Accurate seek keeps the clamped timeline time and shows the decoded sample covering that time, or the first sample at or after it when the stack clips earlier samples. At exact EOS hold the last frame. Steps while paused use ordered sample PTS and decode forward from a preceding keyframe when needed to find the previous or next frame. Repeated steps must work on variable-frame-rate video. Caller increments the revision for each seek or step. Async sample delivery and seek acknowledgements carry the originating revision, with initial revision zero. Discard older callbacks after a newer revision, file replacement or session close. Clear decoder queues on seek, rate discontinuity and EOS loop before accepting samples from the new segment.

## Frame delivery to GPUI

GPUI citations below are relative to the installed `gpui-pre-0.3.15/src` unless a different crate is named. The app imports GPUI exclusively through GPUI Kit 0.12.

| Mechanism | Pinned API and use |
| --- | --- |
| macOS surface | `elements/surface.rs:15–24,34–41,108–114` takes `CFRetained<CVPixelBuffer>` and contains by default. `window.rs:5676–5693` provides `paint_surface` during paint. The Apple renderer accepts **full-range NV12 (`420f`) only**, creating `R8Unorm` and `RG8Unorm` Metal plane textures via the Core Video texture cache (`gpui-pre-apple-0.3.15/src/metal_renderer.rs:1196–1237`). |
| CPU image | `assets.rs:42–78` specifies BGRA `RenderImage`, an owning `new` constructor and an ID used for atlas identity. Turn the owned bytes into `image::RgbaImage` as storage, then `image::Frame::new` and `RenderImage::new([frame])`. The atlas consumes the BGRA channel order. Use `Window::paint_image` in paint (`window.rs:5575–5595`) with frame index 0, contained bounds represented in logical coordinates, and grayscale off. Retire replaced images in the owning window with `Window::drop_image(Arc<RenderImage>)` (`window.rs:5696–5708`) before the next paint. Never evict the current or shared poster entry. |
| Canvas and waveform | `elements/canvas.rs:10–23` supplies prepaint and paint closures. `window.rs:5140` paints quads. Precompute peak bins on the worker, borrow the shared slice in paint and draw bars without per-paint allocation. |
| Foreground handoff | `app/async_context.rs:17–25` stores a non-thread-safe app reference. Keep it on the GPUI foreground. Start the receiver from `Context::spawn` (`app/context.rs:225–240`), update its weak entity only after wakeup and call `Context::notify` (`app/context.rs:216–222`). For frame-only changes, notify the video consumer or use `AnyWindowHandle::update` (`window.rs:8196`) and `Window::refresh` (`window.rs:2740–2747`) on that window outside paint. Use `Global` and `App::set_global` (`global.rs:22`, `app.rs:2734`) to store the narrow state entity handle. |
| Visibility, size and motion | `Window::observe_window_visibility` (`window.rs:2674–2685`), `WindowVisibility` (`platform.rs:89–115`), `Context::observe_window_bounds` (`app/context.rs:397`), `Window::scale_factor` (`window.rs:3507`) and `App::reduce_motion` (`app.rs:1436`). A visibility signal can include full occlusion. Focus and visibility are separate conditions. |

Use a latest-frame mailbox keyed by session and revision with an asynchronous edge-triggered wake, for example a capacity-one `tokio::sync::mpsc` channel in UI. A pending wake suffices for additional frames. Use the same wake for a coalesced latest state, seek acknowledgement, and bounded reliable close, error and extraction completions. Keep close acknowledgements and extraction completions until drained. Limit outstanding extraction IDs to the worker queue capacity plus the in-flight job until the UI consumes completion. Use a swap under a short mutex, then release it before event dispatch or entity update. A producer racing the drain either leaves work in the drained batch or sends another wake. Apply terminal/control events first and reject stale samples. Keep audio/time-only redraws at ≤ 10 Hz while playing, with immediate control updates. Resize the video target after 150 ms of stable bounds and apply a smaller presentation limit immediately by dropping oversized arrivals. Nothing schedules GPUI animation frames while paused, idle, ended or in error. A single delayed spinner or control-hide timer may wake once for the corresponding UI transition.

On Linux and Windows, fit oriented source dimensions into physical display bounds (floor logical width and height × scale factor), with no upscaling and a further cap of 1920 × 1080. Scale before any UI-visible CPU buffer; defer conversion when there is no output target. Bound Openflow-owned CPU frame storage by three live frames and 24 MiB across the worker output, latest-frame mailbox and UI current image, plus at most two atlas entries during replacement. Hold at most two reusable conversion staging buffers inside the worker, sharing the three-frame budget. `RenderImage` has no public way to recover owned bytes, so each published image has fresh immutable storage and a fresh ID. If all frame slots are occupied, replace a pending frame or drop the new sample before allocating. GPUI atlas tiles and native decoder internals have separate lifetimes. macOS holds one pending and one displayed CV buffer, validates the size before publication and caps output negotiation at 3840 × 2160 and the two Openflow-retained buffers at 32 MiB including plane stride. GPUI and the native player can retain their own in-flight buffers until presentation completes.

## Native backends

### macOS AVFoundation

The playback worker serializes `AVURLAsset`, `AVPlayerItem`, `AVPlayer` and `AVPlayerItemVideoOutput` lifetime and commands. `AVPlayerItem` reports `ReadyToPlay` only when its player objects are created on the process main thread, so the worker asks the main run loop to create and later release them through `CFRunLoopPerformBlock` and receives the created objects back over its channel; item readiness is observed on the worker. Seeking and teardown waits stay on the worker, and each worker tick makes one main-thread dispatch for playback state. In the GPUI application the main run loop is the foreground loop. The `macos_playback` test target runs the AVFoundation playback tests on the process main thread and pumps the main run loop while it waits. Use asynchronous asset property loading and item readiness, explicit observer/token removal, a local autorelease pool for each callback/worker turn and bounded cleanup of pending work. `AVPlayer` owns audio output, clock and rate, and AVFoundation supplies muted playback, volume and pitch correction. In the GPUI application, `VideoPlayer` drives Playing frames from `Window::on_next_frame`: it maps host time with `itemTimeForHostTime` and pulls only newly available frames from `AVPlayerItemVideoOutput` inline on the main thread, without notifying `PlaybackRuntime`. A readiness or seek completion while not playing triggers one bounded preroll. Stop polling when paused, suspended or closed. [AVPlayerItemVideoOutput](https://developer.apple.com/documentation/avfoundation/avplayeritemvideooutput), [item-time mapping](https://developer.apple.com/documentation/avfoundation/avplayeritemoutput).

Request `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange` with Metal compatibility and IOSurface-backed pixel buffers. Negotiate dimensions within the retained-byte cap. Preserve presentation orientation. If the source is rotated or not renderable in this format, use AVFoundation video composition or platform conversion to a compatible IOSurface, without copying live frames through CPU memory. GPUI owns the final surface clone for the scene. Use output PTS and transfer the retained result of the Apple copy API exactly once. `CVPixelBuffer` in the bindings is thread-affine by default. Define `pub struct MacVideoSurface(CFRetained<CVPixelBuffer>);` in `macos.rs` with a private field and `pub fn into_pixel_buffer(self) -> CFRetained<CVPixelBuffer>`. A narrowly audited `unsafe impl Send for MacVideoSurface` is sufficient for ownership transfer through the mailbox. After the main thread has created the player objects, move that session bundle once to the playback worker, observe item readiness there and never access it from two threads; make no `Sync` assertion for AVFoundation objects. Only wrap completed, retained, immutable-for-the-lease buffers. Never lock, write or alter attachments after handoff. Verify retention and texture creation on the host. [Core Video buffers](https://developer.apple.com/documentation/corevideo/cvbuffer).

Use native seek tolerances for drag and zero tolerance for release. For a true sync-point drag preview or VFR step, use native sample timing/sync flags with an independent reader when the player seek/step cannot guarantee the requested sample. Use `AVAssetImageGenerator` with preferred track transform and output cap for poster and scrub, and `AVAssetReader` PCM for waveform peaks. Release copy-owned images and sample buffers promptly. Observe item failure/EOS and audio route/reset errors, and fail stale native callbacks by revision.

### Linux GStreamer

Use `playbin` with a video sink bin comprising `videoconvert`, `videoscale`, BGRA caps and clock-synchronized `appsink`. Disable text/subtitle rendering. The physical audio sink (default `autoaudiosink`) supplies the playback clock when available. Use the pipeline system clock for video-only files and clock-synchronized `fakesink` only in tests. Enable `scaletempo` for rate changes. Query position in media time and use segment-adjusted timestamps for comparisons with clock running time. Respect negotiated stride, display rotation, pixel aspect and caps changes. Bound `appsink` to one queued buffer and use drop-oldest behavior (`max-buffers=1`, `drop=true` is compatible with the 1.20 baseline). Handle `new_preroll` once per open or seek. Copy mapped rows before unmapping. Native streaming callbacks publish and return. On the worker use a private GLib main context for the bus watch and command dispatch, or explicitly use bus polling with worker wakeup. Never combine two consumers of the same bus or rely on a default GLib loop provided by GPUI. [playbin](https://gstreamer.freedesktop.org/documentation/playback/playbin.html), [appsink](https://gstreamer.freedesktop.org/documentation/app/appsink.html), [scaletempo](https://gstreamer.freedesktop.org/documentation/audiofx/scaletempo.html).

Use `FLUSH | KEY_UNIT` with snap-nearest for drag and `FLUSH | ACCURATE` for release, matching events to the active seek and segment after async completion. Use an independent `uridecodebin` or `playbin` appsink pipeline for frame, step and PCM extraction, selecting one stream at a time and releasing even on cancellation. Read metadata through caps, tags and `Discoverer`. Translate missing decoder/demuxer element messages and codec-not-found errors to the unsupported presentation. Distinguish missing audio sink and device errors. Set pipelines to `NULL` and remove handlers before close acknowledgement. Use dynamically linked distribution GStreamer 1.20 or later and the base/good plugins for required headless A/V tests. Additional installed native codecs determine H.264/AAC and HEVC availability. The required Linux fixture uses VP8/Opus and has no GPL plugin or FFmpeg dependency.

### Windows Media Foundation

Use `IMFMediaEngine` in frame-server mode with a D3D11 device/`IMFDXGIDeviceManager`, a BGRA-compatible output format and no playback HWND. The engine owns audio output and selects each due video frame against its native A/V clock. Query `GetCurrentTime` for position and call `OnVideoStreamTick` on the playback worker at display cadence while visible and playing. `S_OK` supplies the due sample PTS. `S_FALSE` leaves the current frame unchanged. `TransferVideoFrame` scales into a display-capped DXGI render target. Copy to a bounded CPU-readable staging texture, honor row pitch and force alpha opaque. Skip late or saturated GPU readbacks. Use `IMFMediaEngineEx::SeekTo` approximate mode for drag and normal mode for release, reconcile completion via seek events and allow a bounded post-seek preroll. Use a separate MF Source Reader to probe native stream attributes, extract poster/scrub samples and PCM, and find adjacent VFR PTS for stepping. Use the engine for audible rate, gain, mute and loop. [Media Engine](https://learn.microsoft.com/en-us/windows/win32/api/mfmediaengine/nn-mfmediaengine-imfmediaengine), [frame-server tick](https://learn.microsoft.com/en-us/windows/win32/api/mfmediaengine/nf-mfmediaengine-imfmediaengine-onvideostreamtick).

The playback and extraction workers each initialize their COM apartment as MTA. Balance `CoUninitialize` only after successful COM initialization and after releasing that worker's COM interfaces. Pair process MF startup/shutdown with worker lifetimes. Media Engine callbacks can run on MF threads. The callback object owns only thread-safe event delivery and copies borrowed data before returning. Keep engine and DXGI operations on the owner thread. Remove notification and event delivery on close, shut down the engine, release textures/reader/device interfaces and acknowledge close. Never shut down MF inside a work-queue callback. Unsupported source/codec or absent HEVC extension maps to `UnsupportedCodec` after distinguishing file, device and output errors. Treat DXGI device removal as `DeviceLost` and recreate only on retry. Native behavioral validation requires a Windows machine with Media Foundation enabled.

## Extraction and cache

Probe metadata separately when lists need duration or format. Use one extraction queue for metadata, poster, hover frames and waveform, with visible demand taking precedence over prefetch. Cancel work when demand leaves the visible/prefetch range or project. A native call that cannot be interrupted retains the single running slot until it returns and discards the result. Apply a 5 s deadline to a single image extraction attempt and retain the same cancellation and resource rules if the decoder overshoots. Reject out-of-range requests before allocation. Allow 1–10 scrub frames, 1–2048 waveform bins and a maximum extraction frame size of 1024 × 1024. Hover cards request a 256 px long edge, the viewer timeline preview a 160 logical px width with physical cap, and the visible poster uses the shared media size ladder.

For poster selection start at `min(1 s, 10% duration)`. If black, test the later of those positions, clamped to the last decodable sample, and keep the earliest usable result. If both are black, keep the first valid decoded frame. Use a sampled luma test (at least 98% of samples at or below 8/255 is black). Unknown duration starts at zero. Hover scrub selects the closest actual PTS from ten samples requested at evenly spaced bin centers across the duration. Return fewer when the file has fewer distinct samples or duration is unavailable. Frame extraction returns CPU bytes on all platforms. For waveform, stream decoded PCM into normalized min/max pairs across all channels, interleaved as `[min0, max0, min1, max1, ...]`. Use one bin per requested logical pixel up to the cap, fill gaps with zeros, and aggregate each displayed bar across the covered source bins. Keep up to 2048 min/max pairs per asset in the cache. The waveform painter never decodes or aggregates PCM.

Use an in-memory byte-budgeted LRU of 32 MiB per open project for extraction outputs and a 128 MiB project disk cache for scrub frames and waveform. Key by resolved asset identity, size, modified time, request parameters and cache schema. Remove stale entries opportunistically and discard any result whose file stamp changed during decode. `AppHandle` keeps cache files under a private playback directory in application data, partitioned by project identity, and uses workspace atomic writes. This keeps derived data out of asset lists and project archives. Use a small binary record with lengths validated against the same dimension and count caps before allocation. Cache failures fall back to transient results and log only structured categories. Treat cache contents as disposable derived data.

FFmpeg is a future extraction fallback for poster, scrub and waveform after a native unsupported-codec or missing-decoder result and only when an installed FFmpeg path has been validated. Auxiliary output never changes playback support. The empty `FfmpegSettingsTab` (`crates/ui/src/settings/media_and_local_models.rs:1`) leaves fallback inactive. Test fixture generation may use developer-installed tooling independently of the application.

## UI behavior and lifecycle

`PlaybackState` starts on first use outside render. It subscribes to project lifecycle and keeps a source identity, source-return action and presentation owner with each session ID. Viewer video closes on dismiss or moving to another asset. Canvas video closes when the owning node leaves the viewport, collapses below media rendering, or disappears. Audio can detach from a route and retain the session through the mini player. An audio viewer explicitly closed by the user releases its owned session. Leaving an audio page through navigation, switching tabs or opening settings transfers presentation to the mini player. Project close, source deletion, project switch, mini-player close and accepting another source release the slot and cancel relevant jobs. Losing focus alone leaves playback running. Pause video and suppress its frame production when the owner window becomes hidden through GPUI visibility, including minimization where GPUI reports it. Restore the poster/last frame on visibility return and wait for explicit play. Audio continues while minimized. GPUI combines minimization with other visibility changes and can miss minimize on older Wayland compositors. Keep the platform behavior explicit in verification.

Use shared `MediaFrame`, `MediaCard`, `MediaViewer`, `AttachmentChip`, `InlineAlert`, `FloatingToolbar`, Kit slider and tooltip primitives. Use `AppTheme`, motion policy, the icon concept map and formatted, localized labels. Video starts inline muted on a selected node. In a viewer, known video clips ≤ 15 s autoplay muted when reduced motion is disabled, and loop by default when manually played as well. Longer and unknown-duration clips require play and start with loop disabled. Audio requires play. Set loop independently of rate or mute. Keep user gain and mute preferences for the application session, with forced mute for automatic and new in-node starts. The toolbar hides after two seconds of pointer inactivity during video playback and stays visible while focused, paused, scrubbing, interacting or showing a playback warning. Support the video keyboard bindings in [Media Presentation · Video](../design/MEDIA.md#video) and reserve plain arrows for previous/next asset outside focused slider handling. Waveform seeking and audio shortcuts follow [Media Presentation · Audio](../design/MEDIA.md#audio). Keep the source name-return action after a route change. Register handlers and subscriptions in lifecycle/input code. Render reads the coherent snapshot and paints.

## Errors and fallback actions

| Backend result | Presentation and recovery |
| --- | --- |
| `UnsupportedCodec`, decoder/demuxer `MissingPlugin` | Poster if cached, otherwise media type icon. Viewer `InlineAlert` Info “This codec can't play in the app”, with Play with default app and reveal actions. No install prompt. |
| `FileMissing` | Missing-file frame and original name. Relocate or remove the project reference. Stop even if the OS file handle remains readable. |
| `PermissionDenied` | Permission frame and reveal when permitted. |
| `FileChanged` | Stop, drop stale data and invalidate cached peaks/frames. Playback interrupted warning with retry against a freshly resolved source. |
| `CorruptMedia`, `TimedOut` before playable | Can't preview frame. During playback use the interrupted warning and last frame. |
| `DeviceLost`, `OutputUnavailable`, `Interrupted`, `BackendUnavailable` | Stop on the last safe frame or poster. Playback interrupted `InlineAlert` Warning above the control bar with Retry and Play with default app. Retry builds fresh native resources. |
| `RateUnavailable` | Leave rate and playback intact, report the unavailable speed beside its control. |
| `Busy`, `Cancelled`, `InvalidRequest` | Normal cancellation and superseded work are silent. Queue saturation allows a later visible-demand request. Invalid requests are logged as internal categories and leave the previous presentation intact. |

Use the `MEDIA.md` error treatments and localized `media.player.*` messages. Keep native error codes and sanitized operation names in logs, without paths or URLs. Track position at debug only as aggregated timing and per-frame diagnostics at trace. [Media Presentation · Error States](../design/MEDIA.md#error-states).

## Verification

Generate deterministic fixtures into temporary directories with explicit codecs, duration, audio sample rate, visual frame numbers, and audible markers aligned to known PTS. Use H.264/AAC and HEVC on macOS, VP8/Opus on Linux, and H.264/AAC on Windows with a separate missing-HEVC-extension run. Add short video-only, audio-only, VFR, seek/loop and corrupt/missing-file cases. Commit only fixture generation code or tiny source fixtures. Assert sample selection and audio/visual offset with real audio for A/V sync. At 1× over 60 s, the measured drift must be less than a source frame interval. Report the start/end offset, sample interval and any dropped presentations separately. Headless fake audio tests verify pipeline timing and lifecycle. Repeat open/close, including close during load and extraction cancellation, and inspect resource counts for growth. Run the fake on every target with a toolchain. UI snapshots use deterministic injected posters, peaks and playback state so snapshot capture depends on neither real-time progression nor an installed media plugin.

## Dependencies for approval

Versions below are recommended exact pins. The licence expressions come from versioned Cargo manifests distributed by crates.io. Use MIT or Apache-2.0 where offered. The workspace already resolves the listed Apple support crates, `windows` and `image`. Platform bindings belong in the respective `crates/media/Cargo.toml` target section, with a targeted `Cargo.lock` update. Windows feature names come from the versioned crate manifest. GStreamer uses system libraries; Openflow ships no GStreamer codec plugins, including GPL-linked plugins. There is no separate audio output crate. The Windows row is not approved and the Windows backend is deferred until a Windows validation environment exists; no Windows dependency is declared.

| Target | Dependency and exact version | Licence and upstream | Purpose |
| --- | --- | --- | --- |
| macOS | [`objc2-av-foundation` 0.3.2](https://crates.io/crates/objc2-av-foundation/0.3.2), [`objc2-core-media` 0.3.2](https://crates.io/crates/objc2-core-media/0.3.2), [`objc2-core-video` 0.3.2](https://crates.io/crates/objc2-core-video/0.3.2) | Zlib OR Apache-2.0 OR MIT. Zlib is the additional option. [Upstream](https://github.com/madsmtm/objc2) | Player, asset reader/generator, sample timing and GPUI-compatible pixel buffer bindings. |
| macOS | [`objc2` 0.6.5](https://crates.io/crates/objc2/0.6.5), [`objc2-foundation` 0.3.2](https://crates.io/crates/objc2-foundation/0.3.2), [`block2` 0.6.2](https://crates.io/crates/block2/0.6.2) | MIT. [Upstream](https://github.com/madsmtm/objc2) | ObjC runtime/ownership, local URL/notifications and retained completion blocks. |
| macOS | [`objc2-core-foundation` 0.3.2](https://crates.io/crates/objc2-core-foundation/0.3.2), [`objc2-core-graphics` 0.3.2](https://crates.io/crates/objc2-core-graphics/0.3.2) | Zlib OR Apache-2.0 OR MIT. Zlib is the additional option. [Upstream](https://github.com/madsmtm/objc2) | CF retention matching GPUI and CGImage conversion for extracted stills. |
| Linux | [`gstreamer` 0.24.5](https://crates.io/crates/gstreamer/0.24.5), [`gstreamer-app` 0.24.5](https://crates.io/crates/gstreamer-app/0.24.5), [`gstreamer-video` 0.24.5](https://crates.io/crates/gstreamer-video/0.24.5), [`gstreamer-audio` 0.24.5](https://crates.io/crates/gstreamer-audio/0.24.5), [`gstreamer-pbutils` 0.24.5](https://crates.io/crates/gstreamer-pbutils/0.24.5) | MIT OR Apache-2.0. [Upstream](https://gitlab.freedesktop.org/gstreamer/gstreamer-rs) | Pipeline, sample sink, video layout, PCM negotiation, metadata probe and missing-plugin messages. Enable the `v1_20` feature where needed. |
| Linux | GStreamer core, base and good plugins, system version ≥ 1.20 | LGPL-2.1-or-later system libraries. Verify the installed plugin's linked libraries separately. [Upstream licensing](https://gstreamer.freedesktop.org/documentation/frequently-asked-questions/licensing.html) | System decode, timing and audio sinks. Confirm with `pkg-config` and `gst-inspect-1.0` on the validation host. |
| Windows | [`windows` 0.62.2](https://crates.io/crates/windows/0.62.2), [`windows-core` 0.62.2](https://crates.io/crates/windows-core/0.62.2) | MIT OR Apache-2.0. [Upstream](https://github.com/microsoft/windows-rs) | Enable `Win32_Media_MediaFoundation`, `Win32_System_Com`, `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_System_Ole`, `Win32_System_Variant` and `Win32_System_Com_StructuredStorage` for MF, DXGI and property values. Declare `windows-core` directly because the `implement` macro expands to `::windows_core` paths for COM callbacks. |
| macOS, Windows | AVFoundation/Core Media/Core Video/Metal and Media Foundation/DXGI/D3D11 system frameworks | **Proprietary OS frameworks**. Use OS-provided implementations via the bindings. [Apple](https://developer.apple.com/av-foundation/), [Microsoft](https://learn.microsoft.com/en-us/windows/win32/medfound/microsoft-media-foundation-sdk) | Decode, A/V timing and audio output. |
| UI | [`image` 0.25.10](https://crates.io/crates/image/0.25.10), existing workspace dependency | MIT OR Apache-2.0. [Upstream](https://github.com/image-rs/image) | Own BGRA bytes in the `image::Frame` consumed by GPUI. No new UI image or audio dependency. |
