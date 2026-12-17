use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::contracts::MediaFactsBackend;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as platform;
#[cfg(target_os = "macos")]
use self::macos as platform;
#[cfg(target_os = "windows")]
use self::windows as platform;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    use std::sync::Arc;

    use crate::contracts::MediaFactsBackend;

    use super::{PlaybackBackend, PlaybackError, PlaybackEventSink};

    pub fn backend(_sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
        Err(PlaybackError::BackendUnavailable)
    }

    pub fn facts_backend() -> Result<Arc<dyn MediaFactsBackend>, PlaybackError> {
        Err(PlaybackError::BackendUnavailable)
    }
}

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

impl PlaybackError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedCodec => "media.unsupported_codec",
            Self::MissingPlugin => "media.missing_plugin",
            Self::FileMissing => "media.file_missing",
            Self::FileChanged => "media.file_changed",
            Self::PermissionDenied => "media.permission_denied",
            Self::CorruptMedia => "media.corrupt_media",
            Self::DeviceLost => "media.device_lost",
            Self::OutputUnavailable => "media.output_unavailable",
            Self::RateUnavailable => "media.rate_unavailable",
            Self::TimedOut => "media.timed_out",
            Self::InvalidRequest => "media.invalid_request",
            Self::Busy => "media.busy",
            Self::Cancelled => "media.cancelled",
            Self::BackendUnavailable => "media.backend_unavailable",
            Self::Interrupted => "media.interrupted",
        }
    }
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
        let length = usize::try_from(width)
            .ok()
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

    pub fn size(&self) -> PixelSize {
        self.size
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn encode_png(&self) -> Result<Vec<u8>, PlaybackError> {
        let PixelSize(width, height) = self.size;
        let (pixels, remainder) = self.bytes.as_chunks::<4>();
        if !remainder.is_empty() {
            return Err(PlaybackError::InvalidRequest);
        }
        let mut rgba = Vec::with_capacity(self.bytes.len());
        for pixel in pixels {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
        let mut output = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut output, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|_| PlaybackError::OutputUnavailable)?;
            writer
                .write_image_data(&rgba)
                .map_err(|_| PlaybackError::OutputUnavailable)?;
        }
        Ok(output)
    }
}

#[cfg(target_os = "macos")]
pub use self::macos::MacVideoSurface;
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use self::macos::live_resource_counts;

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
    Frame {
        session: SessionId,
        revision: u64,
        pts: Duration,
        pixels: VideoPixels,
    },
    Seeked {
        session: SessionId,
        revision: u64,
        position: Duration,
    },
    SeekFailed {
        session: SessionId,
        revision: u64,
        error: PlaybackError,
    },
    CommandFailed(SessionId, PlaybackError),
    Closed(SessionId),
    Extracted(ExtractionId, Result<ExtractionResult, PlaybackError>),
}

pub type PlaybackEventSink = Arc<dyn Fn(PlaybackEvent) + Send + Sync>;

pub trait PlaybackBackend: Send + Sync {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError>;
    fn play(&self, session: SessionId) -> Result<(), PlaybackError>;
    fn pause(&self, session: SessionId) -> Result<(), PlaybackError>;
    fn seek(
        &self,
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    ) -> Result<(), PlaybackError>;
    fn step(&self, session: SessionId, revision: u64, step: FrameStep)
    -> Result<(), PlaybackError>;
    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError>;
    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError>;
    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError>;
    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError>;
    fn set_video_size(
        &self,
        session: SessionId,
        size: Option<PixelSize>,
    ) -> Result<(), PlaybackError>;
    fn close(&self, session: SessionId);
    fn extract(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError>;
    fn cancel_extraction(&self, id: ExtractionId);

    fn pulls_display_frames(&self) -> bool {
        false
    }

    fn pull_display_frame(&self, _session: SessionId) -> Option<(Duration, VideoPixels)> {
        None
    }
}

pub enum PlaybackWork {
    Open(SessionId, OpenRequest),
    Close(SessionId),
}

pub fn native_backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
    platform::backend(sink)
}

pub fn native_facts_backend() -> Result<Arc<dyn MediaFactsBackend>, PlaybackError> {
    platform::facts_backend()
}

#[derive(Default)]
pub struct PlaybackArbiter {
    live: Option<SessionId>,
    closing: Option<SessionId>,
    pending: Option<(SessionId, OpenRequest)>,
}

impl PlaybackArbiter {
    pub fn request(&mut self, session: SessionId, request: OpenRequest) -> Option<PlaybackWork> {
        if let Some(live) = self.live {
            self.live = None;
            self.closing = Some(live);
            self.pending = Some((session, request));
            return Some(PlaybackWork::Close(live));
        }
        if self.closing.is_some() {
            self.pending = Some((session, request));
            return None;
        }
        self.live = Some(session);
        Some(PlaybackWork::Open(session, request))
    }

    pub fn closed(&mut self, session: SessionId) -> Option<PlaybackWork> {
        let live = self.live == Some(session);
        let closing = self.closing == Some(session);
        if !live && !closing {
            return None;
        }
        if live {
            self.live = None;
        }
        if closing {
            self.closing = None;
        }
        let (session, request) = self.pending.take()?;
        self.live = Some(session);
        Some(PlaybackWork::Open(session, request))
    }

    pub fn release(&mut self, session: SessionId) -> Option<PlaybackWork> {
        if self
            .pending
            .as_ref()
            .is_some_and(|(pending, _)| *pending == session)
        {
            self.pending = None;
            return None;
        }
        if self.live == Some(session) {
            self.live = None;
            self.closing = Some(session);
            return Some(PlaybackWork::Close(session));
        }
        None
    }

    pub fn accepts(&self, session: SessionId) -> bool {
        self.live == Some(session)
    }
}

const FAKE_FRAME_PERIOD: Duration = Duration::from_millis(40);
const FAKE_EXTRACTION_WAITING: usize = 16;
pub(crate) const MAX_EXTRACTION_FRAME: u32 = 1024;
const MAX_SCRUB_FRAMES: u16 = 10;
const MAX_WAVEFORM_BINS: u16 = 2048;

struct FakeSession {
    session: SessionId,
    status: PlaybackStatus,
    revision: u64,
    position: Duration,
    metadata: Option<Arc<PlaybackMetadata>>,
    rate: PlaybackRate,
    volume: f32,
    muted: bool,
    looping: bool,
    video: bool,
    error: Option<PlaybackError>,
    last_frame_pts: Option<Duration>,
}

impl FakeSession {
    fn new(session: SessionId, request: OpenRequest) -> Self {
        Self {
            session,
            status: PlaybackStatus::Loading,
            revision: 0,
            position: Duration::ZERO,
            metadata: None,
            rate: PlaybackRate::Normal,
            volume: 1.0,
            muted: request.muted,
            looping: request.looping,
            video: request.video_size.is_some(),
            error: None,
            last_frame_pts: None,
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            status: self.status,
            revision: self.revision,
            position: self.position,
            metadata: self.metadata.clone(),
            rate: self.rate,
            volume: self.volume,
            muted: self.muted,
            looping: self.looping,
            buffering: false,
            error: self.error.clone(),
        }
    }

    fn duration(&self) -> Option<Duration> {
        self.metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
    }

    fn visible_video(&self) -> bool {
        self.video
            && self
                .metadata
                .as_ref()
                .is_some_and(|metadata| metadata.video.is_some())
    }

    fn publish_frame(&mut self, events: &mut Vec<PlaybackEvent>) {
        if !self.visible_video() {
            return;
        }
        let pts = frame_pts(self.position);
        if self.last_frame_pts.is_some_and(|last| pts <= last) {
            return;
        }
        self.last_frame_pts = Some(pts);
        let Some(pixels) = blue_frame() else {
            return;
        };
        events.push(PlaybackEvent::Frame {
            session: self.session,
            revision: self.revision,
            pts,
            pixels,
        });
    }
}

#[derive(Default)]
struct ExtractionQueue {
    active: Option<ExtractionId>,
    waiting: VecDeque<ExtractionId>,
}

#[derive(Default)]
struct FakeState {
    session: Option<FakeSession>,
    extraction: ExtractionQueue,
    pulls_display_frames: bool,
    display_frames: VecDeque<(SessionId, Duration)>,
}

impl FakeState {
    fn session_mut(&mut self, session: SessionId) -> Option<&mut FakeSession> {
        self.session
            .as_mut()
            .filter(|current| current.session == session)
    }

    fn playing_session_mut(&mut self) -> Option<&mut FakeSession> {
        self.session
            .as_mut()
            .filter(|current| current.status == PlaybackStatus::Playing)
    }

    fn owns(&self, session: SessionId) -> bool {
        self.session
            .as_ref()
            .is_some_and(|current| current.session == session)
    }
}

pub struct FakePlaybackBackend {
    sink: PlaybackEventSink,
    state: Mutex<FakeState>,
}

impl FakePlaybackBackend {
    pub fn new(sink: PlaybackEventSink) -> Self {
        Self {
            sink,
            state: Mutex::new(FakeState::default()),
        }
    }

    pub fn complete_open(
        &self,
        session: SessionId,
        result: Result<PlaybackMetadata, PlaybackError>,
    ) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return;
            };
            if current.status != PlaybackStatus::Loading {
                return;
            }
            match result {
                Ok(metadata) => {
                    current.metadata = Some(Arc::new(metadata));
                    current.status = PlaybackStatus::Ready;
                    current.position = Duration::ZERO;
                    current.last_frame_pts = None;
                    events.push(PlaybackEvent::State(session, current.snapshot()));
                    current.publish_frame(&mut events);
                }
                Err(error) => {
                    current.status = PlaybackStatus::Error;
                    current.error = Some(error);
                    events.push(PlaybackEvent::State(session, current.snapshot()));
                }
            }
        }
        self.emit(events);
    }

    pub fn advance(&self, elapsed: Duration) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.playing_session_mut() else {
                return;
            };
            let target = current
                .position
                .saturating_add(apply_rate(current.rate, elapsed));
            match current.duration() {
                Some(duration) if duration.is_zero() => {
                    current.position = Duration::ZERO;
                    current.status = PlaybackStatus::Ended;
                }
                Some(duration) if current.looping => {
                    current.position = wrap(target, duration);
                    current.last_frame_pts = None;
                }
                Some(duration) if target >= duration => {
                    current.position = duration;
                    current.status = PlaybackStatus::Ended;
                }
                Some(_) | None => {
                    current.position = target;
                }
            }
            events.push(PlaybackEvent::State(current.session, current.snapshot()));
            current.publish_frame(&mut events);
        }
        self.emit(events);
    }

    pub fn fail(&self, session: SessionId, error: PlaybackError) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return;
            };
            if current.status == PlaybackStatus::Error {
                return;
            }
            current.status = PlaybackStatus::Error;
            current.error = Some(error);
            events.push(PlaybackEvent::State(session, current.snapshot()));
        }
        self.emit(events);
    }

    pub fn complete_extraction(
        &self,
        id: ExtractionId,
        result: Result<ExtractionResult, PlaybackError>,
    ) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let queue = &mut state.extraction;
            if queue.active != Some(id) {
                return;
            }
            queue.active = queue.waiting.pop_front();
            events.push(PlaybackEvent::Extracted(id, result));
        }
        self.emit(events);
    }

    pub fn set_pulls_display_frames(&self, pulls: bool) {
        self.lock().pulls_display_frames = pulls;
    }

    pub fn queue_display_frame(&self, session: SessionId, pts: Duration) {
        self.lock().display_frames.push_back((session, pts));
    }

    pub fn extraction_ids(&self) -> Vec<ExtractionId> {
        let state = self.lock();
        let mut ids = Vec::new();
        if let Some(active) = state.extraction.active {
            ids.push(active);
        }
        ids.extend(state.extraction.waiting.iter().copied());
        ids
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, events: Vec<PlaybackEvent>) {
        for event in events {
            (self.sink)(event);
        }
    }

    fn mutate(
        &self,
        session: SessionId,
        change: impl FnOnce(&mut FakeSession),
    ) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return Err(PlaybackError::InvalidRequest);
            };
            change(current);
            events.push(PlaybackEvent::State(session, current.snapshot()));
        }
        self.emit(events);
        Ok(())
    }
}

impl PlaybackBackend for FakePlaybackBackend {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            if state.session.is_some() {
                return Err(PlaybackError::Busy);
            }
            let current = FakeSession::new(session, request);
            events.push(PlaybackEvent::State(session, current.snapshot()));
            state.session = Some(current);
        }
        self.emit(events);
        Ok(())
    }

    fn play(&self, session: SessionId) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return Err(PlaybackError::InvalidRequest);
            };
            match current.status {
                PlaybackStatus::Ready | PlaybackStatus::Paused => {
                    current.status = PlaybackStatus::Playing;
                }
                PlaybackStatus::Ended => {
                    current.status = PlaybackStatus::Playing;
                    current.position = Duration::ZERO;
                    current.last_frame_pts = None;
                }
                PlaybackStatus::Playing => return Ok(()),
                PlaybackStatus::Idle | PlaybackStatus::Loading | PlaybackStatus::Error => {
                    return Err(PlaybackError::InvalidRequest);
                }
            }
            events.push(PlaybackEvent::State(session, current.snapshot()));
            current.publish_frame(&mut events);
        }
        self.emit(events);
        Ok(())
    }

    fn pause(&self, session: SessionId) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return Err(PlaybackError::InvalidRequest);
            };
            match current.status {
                PlaybackStatus::Playing => {
                    current.status = PlaybackStatus::Paused;
                }
                PlaybackStatus::Paused => return Ok(()),
                PlaybackStatus::Idle
                | PlaybackStatus::Loading
                | PlaybackStatus::Ready
                | PlaybackStatus::Ended
                | PlaybackStatus::Error => return Err(PlaybackError::InvalidRequest),
            }
            events.push(PlaybackEvent::State(session, current.snapshot()));
        }
        self.emit(events);
        Ok(())
    }

    fn seek(
        &self,
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    ) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return Err(PlaybackError::InvalidRequest);
            };
            if revision <= current.revision {
                return Ok(());
            }
            current.revision = revision;
            let target = clamp_time(time, current.duration());
            current.position = match mode {
                SeekMode::Keyframe => Duration::from_secs(target.as_secs()),
                SeekMode::Accurate => target,
            };
            current.last_frame_pts = None;
            events.push(PlaybackEvent::Seeked {
                session,
                revision,
                position: current.position,
            });
            current.publish_frame(&mut events);
        }
        self.emit(events);
        Ok(())
    }

    fn step(
        &self,
        session: SessionId,
        revision: u64,
        step: FrameStep,
    ) -> Result<(), PlaybackError> {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let Some(current) = state.session_mut(session) else {
                return Err(PlaybackError::InvalidRequest);
            };
            if revision <= current.revision {
                return Ok(());
            }
            current.revision = revision;
            let base = frame_pts(current.position);
            let target = match step {
                FrameStep::Next => base.saturating_add(FAKE_FRAME_PERIOD),
                FrameStep::Previous => base.saturating_sub(FAKE_FRAME_PERIOD),
            };
            current.position = clamp_time(target, current.duration());
            current.status = PlaybackStatus::Paused;
            current.last_frame_pts = None;
            events.push(PlaybackEvent::State(session, current.snapshot()));
            events.push(PlaybackEvent::Seeked {
                session,
                revision,
                position: current.position,
            });
            current.publish_frame(&mut events);
        }
        self.emit(events);
        Ok(())
    }

    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError> {
        self.mutate(session, |current| current.rate = rate)
    }

    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError> {
        if !volume.is_finite() {
            return Err(PlaybackError::InvalidRequest);
        }
        self.mutate(session, |current| current.volume = volume.clamp(0.0, 1.0))
    }

    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError> {
        self.mutate(session, |current| current.muted = muted)
    }

    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError> {
        self.mutate(session, |current| current.looping = looping)
    }

    fn set_video_size(
        &self,
        session: SessionId,
        size: Option<PixelSize>,
    ) -> Result<(), PlaybackError> {
        self.mutate(session, |current| current.video = size.is_some())
    }

    fn close(&self, session: SessionId) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            if !state.owns(session) {
                return;
            }
            state.session = None;
            events.push(PlaybackEvent::Closed(session));
        }
        self.emit(events);
    }

    fn extract(
        &self,
        id: ExtractionId,
        _path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        if !valid_extraction_request(&request) {
            return Err(PlaybackError::InvalidRequest);
        }
        let mut state = self.lock();
        let queue = &mut state.extraction;
        if queue.active == Some(id) || queue.waiting.contains(&id) {
            return Err(PlaybackError::InvalidRequest);
        }
        if queue.active.is_none() {
            queue.active = Some(id);
            return Ok(());
        }
        if queue.waiting.len() < FAKE_EXTRACTION_WAITING {
            queue.waiting.push_back(id);
            return Ok(());
        }
        Err(PlaybackError::Busy)
    }

    fn cancel_extraction(&self, id: ExtractionId) {
        let mut events = Vec::new();
        {
            let mut state = self.lock();
            let queue = &mut state.extraction;
            if queue.active == Some(id) {
                queue.active = queue.waiting.pop_front();
                events.push(PlaybackEvent::Extracted(id, Err(PlaybackError::Cancelled)));
            } else if queue.waiting.contains(&id) {
                queue.waiting.retain(|queued| *queued != id);
                events.push(PlaybackEvent::Extracted(id, Err(PlaybackError::Cancelled)));
            }
        }
        self.emit(events);
    }

    fn pulls_display_frames(&self) -> bool {
        self.lock().pulls_display_frames
    }

    fn pull_display_frame(&self, session: SessionId) -> Option<(Duration, VideoPixels)> {
        let mut state = self.lock();
        if !state.pulls_display_frames || !state.owns(session) {
            return None;
        }
        let index = state
            .display_frames
            .iter()
            .position(|(queued, _)| *queued == session)?;
        let (_, pts) = state.display_frames.remove(index)?;
        let pixels = blue_frame()?;
        Some((pts, pixels))
    }
}

fn apply_rate(rate: PlaybackRate, elapsed: Duration) -> Duration {
    let (numerator, denominator) = match rate {
        PlaybackRate::Half => (1u128, 2u128),
        PlaybackRate::Normal => (1, 1),
        PlaybackRate::OneAndHalf => (3, 2),
        PlaybackRate::Double => (2, 1),
    };
    let nanos = elapsed.as_nanos().saturating_mul(numerator) / denominator;
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

fn wrap(time: Duration, duration: Duration) -> Duration {
    if duration.is_zero() {
        return Duration::ZERO;
    }
    let nanos = time.as_nanos() % duration.as_nanos();
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

fn clamp_time(time: Duration, duration: Option<Duration>) -> Duration {
    match duration {
        Some(duration) => time.min(duration),
        None => time,
    }
}

fn frame_pts(position: Duration) -> Duration {
    let period = FAKE_FRAME_PERIOD.as_millis();
    let millis = position.as_millis() / period * period;
    Duration::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
}

fn blue_frame() -> Option<VideoPixels> {
    let bytes = [255u8, 0, 0, 255].repeat(4);
    BgraFrame::new(PixelSize(2, 2), bytes)
        .ok()
        .map(VideoPixels::Bgra)
}

fn valid_extraction_request(request: &ExtractionRequest) -> bool {
    match request {
        ExtractionRequest::Metadata => true,
        ExtractionRequest::Poster { max_size } => valid_frame_size(*max_size),
        ExtractionRequest::ScrubFrames { count, max_size } => {
            (1..=MAX_SCRUB_FRAMES).contains(count) && valid_frame_size(*max_size)
        }
        ExtractionRequest::Waveform { bins } => (1..=MAX_WAVEFORM_BINS).contains(bins),
    }
}

fn valid_frame_size(size: PixelSize) -> bool {
    let PixelSize(width, height) = size;
    (1..=MAX_EXTRACTION_FRAME).contains(&width) && (1..=MAX_EXTRACTION_FRAME).contains(&height)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;

    struct Recorder {
        events: Arc<Mutex<Vec<PlaybackEvent>>>,
    }

    impl Recorder {
        fn new() -> (Self, PlaybackEventSink) {
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = events.clone();
            let sink: PlaybackEventSink = Arc::new(move |event| {
                captured
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(event);
            });
            (Self { events }, sink)
        }

        fn take(&self) -> Vec<PlaybackEvent> {
            let mut events = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *events)
        }
    }

    fn session(id: u64) -> SessionId {
        SessionId(id)
    }

    fn extraction(id: u64) -> ExtractionId {
        ExtractionId(id)
    }

    fn video_request() -> OpenRequest {
        OpenRequest {
            video_size: Some(PixelSize(640, 360)),
            ..OpenRequest::default()
        }
    }

    fn video_metadata(duration_ms: u64) -> PlaybackMetadata {
        PlaybackMetadata {
            duration: Some(Duration::from_millis(duration_ms)),
            video: Some(VideoMetadata {
                size: Some(PixelSize(640, 360)),
                frame_rate: Some(30.0),
                codec: Some("vp8".to_owned()),
            }),
            audio: Some(AudioMetadata {
                sample_rate: Some(48_000),
                channels: Some(2),
                codec: Some("opus".to_owned()),
            }),
        }
    }

    fn states(events: &[PlaybackEvent]) -> Vec<(SessionId, PlaybackStatus, Duration)> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::State(session, snapshot) => {
                    Some((*session, snapshot.status, snapshot.position))
                }
                PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    fn snapshots(events: &[PlaybackEvent]) -> Vec<PlaybackSnapshot> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::State(_, snapshot) => Some(snapshot.clone()),
                PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    fn frames(events: &[PlaybackEvent]) -> Vec<(SessionId, u64, Duration)> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Frame {
                    session,
                    revision,
                    pts,
                    ..
                } => Some((*session, *revision, *pts)),
                PlaybackEvent::State(..)
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    fn seeked(events: &[PlaybackEvent]) -> Vec<(SessionId, u64, Duration)> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Seeked {
                    session,
                    revision,
                    position,
                } => Some((*session, *revision, *position)),
                PlaybackEvent::State(..)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    fn closed_sessions(events: &[PlaybackEvent]) -> Vec<SessionId> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Closed(session) => Some(*session),
                PlaybackEvent::State(..)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    fn extracted_errors(events: &[PlaybackEvent]) -> Vec<(ExtractionId, Option<PlaybackError>)> {
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::Extracted(id, result) => Some((*id, result.as_ref().err().cloned())),
                PlaybackEvent::State(..)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..) => None,
            })
            .collect()
    }

    fn opened(work: Option<PlaybackWork>) -> Option<SessionId> {
        match work {
            Some(PlaybackWork::Open(session, _)) => Some(session),
            Some(PlaybackWork::Close(_)) | None => None,
        }
    }

    fn closing(work: Option<PlaybackWork>) -> Option<SessionId> {
        match work {
            Some(PlaybackWork::Close(session)) => Some(session),
            Some(PlaybackWork::Open(..)) | None => None,
        }
    }

    #[test]
    fn fake_state_machine_reaches_ended_and_error() {
        let (recorder, sink) = Recorder::new();
        let backend = FakePlaybackBackend::new(sink);
        assert!(recorder.take().is_empty());

        assert_eq!(backend.open(session(1), video_request()), Ok(()));
        let observed = states(&recorder.take());
        let expected = vec![(session(1), PlaybackStatus::Loading, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(
            backend.open(session(2), video_request()),
            Err(PlaybackError::Busy)
        );
        assert!(recorder.take().is_empty());

        backend.complete_open(session(1), Ok(video_metadata(100)));
        let events = recorder.take();
        let observed = states(&events);
        let expected = vec![(session(1), PlaybackStatus::Ready, Duration::ZERO)];
        assert_eq!(observed, expected);
        let observed = frames(&events);
        let expected = vec![(session(1), 0, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(backend.play(session(1)), Ok(()));
        let observed = states(&recorder.take());
        let expected = vec![(session(1), PlaybackStatus::Playing, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(backend.pause(session(1)), Ok(()));
        assert_eq!(backend.play(session(1)), Ok(()));
        let observed: Vec<PlaybackStatus> = states(&recorder.take())
            .into_iter()
            .map(|state| state.1)
            .collect();
        let expected = vec![PlaybackStatus::Paused, PlaybackStatus::Playing];
        assert_eq!(observed, expected);

        backend.advance(Duration::from_millis(200));
        let observed = states(&recorder.take());
        let last = observed.last();
        assert_eq!(last.map(|state| state.1), Some(PlaybackStatus::Ended));
        assert_eq!(last.map(|state| state.2), Some(Duration::from_millis(100)));

        assert_eq!(backend.play(session(1)), Ok(()));
        let events = recorder.take();
        let observed = states(&events);
        let expected = vec![(session(1), PlaybackStatus::Playing, Duration::ZERO)];
        assert_eq!(observed, expected);
        let observed = frames(&events);
        let expected = vec![(session(1), 0, Duration::ZERO)];
        assert_eq!(observed, expected);

        backend.close(session(1));
        backend.close(session(1));
        assert_eq!(closed_sessions(&recorder.take()), vec![session(1)]);

        assert_eq!(backend.open(session(2), video_request()), Ok(()));
        let observed = states(&recorder.take());
        let expected = vec![(session(2), PlaybackStatus::Loading, Duration::ZERO)];
        assert_eq!(observed, expected);
        backend.complete_open(session(2), Err(PlaybackError::CorruptMedia));
        let observed = states(&recorder.take());
        let expected = vec![(session(2), PlaybackStatus::Error, Duration::ZERO)];
        assert_eq!(observed, expected);
        assert_eq!(backend.play(session(2)), Err(PlaybackError::InvalidRequest));
        backend.advance(Duration::from_millis(500));
        assert!(recorder.take().is_empty());
        backend.close(session(2));
        assert_eq!(closed_sessions(&recorder.take()), vec![session(2)]);

        assert_eq!(backend.open(session(3), video_request()), Ok(()));
        backend.complete_open(session(3), Ok(video_metadata(1000)));
        assert_eq!(backend.play(session(3)), Ok(()));
        recorder.take();
        backend.fail(session(3), PlaybackError::DeviceLost);
        let events = recorder.take();
        let observed = states(&events);
        let last = observed.last();
        assert_eq!(last.map(|state| state.1), Some(PlaybackStatus::Error));
        let error = snapshots(&events)
            .last()
            .and_then(|snapshot| snapshot.error.clone());
        assert_eq!(error, Some(PlaybackError::DeviceLost));
        backend.advance(Duration::from_millis(500));
        assert!(recorder.take().is_empty());
    }

    #[test]
    fn fake_seek_clamps_and_keeps_latest_revision() {
        let (recorder, sink) = Recorder::new();
        let backend = FakePlaybackBackend::new(sink);
        assert_eq!(backend.open(session(1), video_request()), Ok(()));
        backend.complete_open(session(1), Ok(video_metadata(2000)));
        recorder.take();

        let work = backend.seek(session(1), 1, Duration::from_secs(10), SeekMode::Accurate);
        assert_eq!(work, Ok(()));
        let events = recorder.take();
        let observed = seeked(&events);
        let expected = vec![(session(1), 1, Duration::from_secs(2))];
        assert_eq!(observed, expected);
        let observed = frames(&events);
        let expected = vec![(session(1), 1, Duration::from_secs(2))];
        assert_eq!(observed, expected);

        let work = backend.seek(
            session(1),
            2,
            Duration::from_millis(1500),
            SeekMode::Accurate,
        );
        assert_eq!(work, Ok(()));
        let observed = seeked(&recorder.take());
        let expected = vec![(session(1), 2, Duration::from_millis(1500))];
        assert_eq!(observed, expected);

        let work = backend.seek(
            session(1),
            3,
            Duration::from_millis(1500),
            SeekMode::Keyframe,
        );
        assert_eq!(work, Ok(()));
        let observed = seeked(&recorder.take());
        let expected = vec![(session(1), 3, Duration::from_secs(1))];
        assert_eq!(observed, expected);

        let work = backend.seek(
            session(1),
            3,
            Duration::from_millis(200),
            SeekMode::Accurate,
        );
        assert_eq!(work, Ok(()));
        assert!(recorder.take().is_empty());

        let work = backend.seek(session(1), 2, Duration::ZERO, SeekMode::Accurate);
        assert_eq!(work, Ok(()));
        assert!(recorder.take().is_empty());

        let work = backend.seek(session(1), 4, Duration::ZERO, SeekMode::Accurate);
        assert_eq!(work, Ok(()));
        let observed = seeked(&recorder.take());
        let expected = vec![(session(1), 4, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(backend.step(session(1), 5, FrameStep::Next), Ok(()));
        let events = recorder.take();
        let observed = seeked(&events);
        let expected = vec![(session(1), 5, Duration::from_millis(40))];
        assert_eq!(observed, expected);
        let observed = frames(&events);
        let expected = vec![(session(1), 5, Duration::from_millis(40))];
        assert_eq!(observed, expected);
        let observed = states(&events);
        let last = observed.last();
        assert_eq!(last.map(|state| state.1), Some(PlaybackStatus::Paused));

        assert_eq!(backend.step(session(1), 6, FrameStep::Previous), Ok(()));
        let observed = seeked(&recorder.take());
        let expected = vec![(session(1), 6, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(backend.step(session(1), 6, FrameStep::Next), Ok(()));
        assert!(recorder.take().is_empty());

        assert_eq!(backend.set_volume(session(1), 2.5), Ok(()));
        let volume = snapshots(&recorder.take())
            .last()
            .map(|snapshot| snapshot.volume);
        assert_eq!(volume, Some(1.0));
        assert_eq!(backend.set_volume(session(1), -1.0), Ok(()));
        let volume = snapshots(&recorder.take())
            .last()
            .map(|snapshot| snapshot.volume);
        assert_eq!(volume, Some(0.0));
        assert_eq!(backend.set_volume(session(1), 0.25), Ok(()));
        let volume = snapshots(&recorder.take())
            .last()
            .map(|snapshot| snapshot.volume);
        assert_eq!(volume, Some(0.25));
        assert_eq!(
            backend.set_volume(session(1), f32::NAN),
            Err(PlaybackError::InvalidRequest)
        );
        assert!(recorder.take().is_empty());
        let volume = backend.set_volume(session(1), f32::INFINITY);
        assert_eq!(volume, Err(PlaybackError::InvalidRequest));
        assert!(recorder.take().is_empty());
    }

    #[test]
    fn arbiter_waits_for_release_and_opens_latest() {
        let mut arbiter = PlaybackArbiter::default();
        let a = session(1);
        let b = session(2);
        let c = session(3);

        assert_eq!(opened(arbiter.request(a, video_request())), Some(a));
        assert!(arbiter.accepts(a));

        assert_eq!(closing(arbiter.request(b, video_request())), Some(a));
        assert!(!arbiter.accepts(a));
        assert!(!arbiter.accepts(b));
        assert!(arbiter.request(c, video_request()).is_none());
        assert!(!arbiter.accepts(b));
        assert!(!arbiter.accepts(c));

        assert_eq!(opened(arbiter.closed(a)), Some(c));
        assert!(arbiter.accepts(c));
        assert!(!arbiter.accepts(a));
        assert!(arbiter.closed(a).is_none());
        assert!(arbiter.closed(b).is_none());
        assert!(arbiter.accepts(c));

        assert_eq!(closing(arbiter.request(b, video_request())), Some(c));
        assert!(arbiter.release(b).is_none());
        assert!(arbiter.closed(c).is_none());
        assert!(!arbiter.accepts(c));

        assert_eq!(opened(arbiter.request(a, video_request())), Some(a));
        assert!(arbiter.closed(a).is_none());
        assert!(!arbiter.accepts(a));

        assert_eq!(opened(arbiter.request(b, video_request())), Some(b));
        assert!(arbiter.accepts(b));
        assert_eq!(closing(arbiter.release(b)), Some(b));
        assert!(arbiter.release(b).is_none());
    }

    #[test]
    fn fake_paused_is_quiescent_and_loop_wraps() {
        let (recorder, sink) = Recorder::new();
        let backend = FakePlaybackBackend::new(sink);
        assert_eq!(backend.open(session(1), video_request()), Ok(()));
        backend.complete_open(session(1), Ok(video_metadata(100)));
        assert_eq!(backend.play(session(1)), Ok(()));
        assert_eq!(backend.pause(session(1)), Ok(()));
        recorder.take();

        backend.advance(Duration::from_millis(120));
        assert!(recorder.take().is_empty());

        assert_eq!(backend.set_rate(session(1), PlaybackRate::Double), Ok(()));
        assert_eq!(backend.set_looping(session(1), true), Ok(()));
        recorder.take();

        assert_eq!(backend.play(session(1)), Ok(()));
        recorder.take();

        backend.advance(Duration::from_millis(60));
        let observed = states(&recorder.take());
        let position = Duration::from_millis(20);
        let expected = vec![(session(1), PlaybackStatus::Playing, position)];
        assert_eq!(observed, expected);

        backend.advance(Duration::from_millis(40));
        let observed = states(&recorder.take());
        let expected = vec![(session(1), PlaybackStatus::Playing, Duration::ZERO)];
        assert_eq!(observed, expected);

        assert_eq!(backend.set_looping(session(1), false), Ok(()));
        assert_eq!(backend.set_rate(session(1), PlaybackRate::Half), Ok(()));
        recorder.take();

        backend.advance(Duration::from_millis(400));
        let observed = states(&recorder.take());
        let position = Duration::from_millis(100);
        let expected = vec![(session(1), PlaybackStatus::Ended, position)];
        assert_eq!(observed, expected);
    }

    #[test]
    fn fake_extraction_is_serial_bounded_and_cancelable() {
        let (recorder, sink) = Recorder::new();
        let backend = FakePlaybackBackend::new(sink);
        let path = PathBuf::from("/media/clip.webm");
        let request = ExtractionRequest::Poster {
            max_size: PixelSize(256, 256),
        };

        for index in 1..=17u64 {
            let accepted = backend.extract(extraction(index), path.clone(), request.clone());
            assert_eq!(accepted, Ok(()));
        }
        let rejected = backend.extract(extraction(18), path.clone(), request.clone());
        assert_eq!(rejected, Err(PlaybackError::Busy));
        assert!(recorder.take().is_empty());

        backend.cancel_extraction(extraction(5));
        let observed = extracted_errors(&recorder.take());
        assert_eq!(
            observed,
            vec![(extraction(5), Some(PlaybackError::Cancelled))]
        );

        backend.cancel_extraction(extraction(1));
        let observed = extracted_errors(&recorder.take());
        assert_eq!(
            observed,
            vec![(extraction(1), Some(PlaybackError::Cancelled))]
        );

        let result = ExtractionResult::Metadata(video_metadata(1000));
        backend.complete_extraction(extraction(3), Ok(result));
        assert!(recorder.take().is_empty());

        let result = ExtractionResult::Waveform(Arc::from(vec![0.0f32, 0.5, -1.0, 1.0]));
        backend.complete_extraction(extraction(2), Ok(result));
        let observed = extracted_errors(&recorder.take());
        assert_eq!(observed, vec![(extraction(2), None)]);

        let result = ExtractionResult::Metadata(video_metadata(1000));
        backend.complete_extraction(extraction(2), Ok(result));
        assert!(recorder.take().is_empty());

        let invalid = ExtractionRequest::ScrubFrames {
            count: 0,
            max_size: PixelSize(256, 256),
        };
        let rejected = backend.extract(extraction(19), path.clone(), invalid);
        assert_eq!(rejected, Err(PlaybackError::InvalidRequest));

        let invalid = ExtractionRequest::Waveform { bins: 0 };
        let rejected = backend.extract(extraction(20), path.clone(), invalid);
        assert_eq!(rejected, Err(PlaybackError::InvalidRequest));

        let invalid = ExtractionRequest::ScrubFrames {
            count: 11,
            max_size: PixelSize(2048, 1024),
        };
        let rejected = backend.extract(extraction(21), path, invalid);
        assert_eq!(rejected, Err(PlaybackError::InvalidRequest));
    }

    #[test]
    fn bgra_frame_checks_dimensions_and_exact_length() {
        let blue = [255u8, 0, 0, 255].repeat(4);
        assert!(BgraFrame::new(PixelSize(2, 2), blue).is_ok());
        assert!(matches!(
            BgraFrame::new(PixelSize(0, 2), Vec::new()),
            Err(PlaybackError::InvalidRequest)
        ));
        assert!(matches!(
            BgraFrame::new(PixelSize(2, 0), Vec::new()),
            Err(PlaybackError::InvalidRequest)
        ));
        assert!(matches!(
            BgraFrame::new(PixelSize(2, 2), vec![0; 15]),
            Err(PlaybackError::InvalidRequest)
        ));
    }
}
