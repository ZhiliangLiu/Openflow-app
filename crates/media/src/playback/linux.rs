use std::collections::VecDeque;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gstreamer as gst;
use gstreamer_app::{AppSink, AppSinkCallbacks};
use gstreamer_audio as gst_audio;
use gstreamer_pbutils::prelude::*;
use gstreamer_pbutils::{Discoverer, DiscovererInfo, DiscovererResult};
use gstreamer_video as gst_video;
use types::CancellationToken;

use crate::contracts::{
    AudioFacts, ExtractedFrame, FrameExtractionRequest, FrameSchedule, MAX_FRAME_EDGE,
    MediaFactRequest, MediaFacts, MediaFactsBackend, MediaType, media_type_for_mime,
    mime_type_for_path, trim_frame_times_to_display,
};

use super::{
    AudioMetadata, BgraFrame, ExtractionId, ExtractionRequest, ExtractionResult, FrameStep,
    OpenRequest, PixelSize, PlaybackBackend, PlaybackError, PlaybackEvent, PlaybackEventSink,
    PlaybackMetadata, PlaybackRate, PlaybackSnapshot, PlaybackStatus, SeekMode, SessionId,
    VideoMetadata, VideoPixels,
};

const WORKER_POLL: Duration = Duration::from_millis(20);
const POSITION_TICK: Duration = Duration::from_millis(100);
const STATE_TIMEOUT: Duration = Duration::from_secs(8);
const SEEK_TIMEOUT: Duration = Duration::from_secs(5);
const SEEK_ACK_TOLERANCE: Duration = Duration::from_millis(500);
const SOURCE_CHECK_INTERVAL: Duration = Duration::from_secs(1);
const EXTRACTION_TIMEOUT: Duration = Duration::from_secs(5);
const FRAME_START_MARGIN: Duration = Duration::from_micros(1);
const FACTS_SCAN_TIMEOUT: Duration = Duration::from_secs(120);
const CONVERSION_WAIT: Duration = Duration::from_millis(100);
const DISCOVERY_TIMEOUT_SECONDS: u64 = 5;
const DEFAULT_FRAME_PERIOD: Duration = Duration::from_millis(40);
const STEP_SEARCH_WINDOW: Duration = Duration::from_secs(2);
const MAX_FRAME_WIDTH: u32 = 1920;
const MAX_FRAME_HEIGHT: u32 = 1080;
const MAX_FRAME_BYTES: usize = (MAX_FRAME_EDGE as usize) * (MAX_FRAME_EDGE as usize) * 4;
const EXTRACTION_WAITING: usize = 16;
const MAX_AUDIO_CHANNELS: usize = 8;
const AUDIO_SINK_ENV: &str = "GST_AUDIO_SINK";
// Tests run on hosts without an audio device; fakesink still supplies the pipeline clock.
const DEFAULT_AUDIO_SINK: &str = if cfg!(test) {
    "fakesink"
} else {
    "autoaudiosink"
};

pub(super) fn backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
    gst::init().map_err(|_| PlaybackError::BackendUnavailable)?;
    let control = Arc::new(Control::new(sink));
    let (commands, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("media-playback".to_owned())
        .spawn({
            let control = control.clone();
            move || run_playback_worker(receiver, control)
        })
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let extraction = Arc::new(ExtractionQueue::new(control.clone()));
    let (wake, wake_receiver) = mpsc::channel();
    thread::Builder::new()
        .name("media-extraction".to_owned())
        .spawn({
            let extraction = extraction.clone();
            let control = control.clone();
            move || run_extraction_worker(extraction, control, wake_receiver)
        })
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    Ok(Arc::new(GStreamerBackend {
        control,
        commands,
        extraction,
        wake,
    }))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

trait CancellationCheck {
    fn is_cancelled(&self) -> bool;
}

impl CancellationCheck for AtomicBool {
    fn is_cancelled(&self) -> bool {
        self.load(Ordering::Acquire)
    }
}

impl CancellationCheck for CancellationToken {
    fn is_cancelled(&self) -> bool {
        CancellationToken::is_cancelled(self)
    }
}

pub(super) fn facts_backend() -> Result<Arc<dyn MediaFactsBackend>, PlaybackError> {
    gst::init().map_err(|_| PlaybackError::BackendUnavailable)?;
    Ok(Arc::new(GStreamerFactsBackend))
}

struct GStreamerFactsBackend;

impl MediaFactsBackend for GStreamerFactsBackend {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError> {
        let stamp = source_stamp(request.path())?;
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        let result = probe_facts(request, cancel);
        finish_with_source_check(request.path(), stamp, result)
    }

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError> {
        let stamp = source_stamp(request.path())?;
        let metadata = discover(request.path())?;
        let source = metadata.video.as_ref().and_then(|video| video.size);
        let session = DecodeSession::open(
            request.path(),
            DecodeKind::Video,
            frame_caps(fitted_caps(source, request.max_size()))?,
        )?;
        let inside_frame = request
            .presentation_time()
            .saturating_add(FRAME_START_MARGIN);
        let raw = frame_at(&session, inside_frame, cancel)?;
        let (media_time, frame) = convert_frame(raw)?;
        let presentation_time = media_time.saturating_sub(request.timeline_origin());
        let result = ExtractedFrame::new(presentation_time, media_time, frame);
        finish_with_source_check(request.path(), stamp, Ok(result))
    }
}

fn probe_facts(
    request: &MediaFactRequest,
    cancel: &CancellationToken,
) -> Result<MediaFacts, PlaybackError> {
    let info = discover_info(request.path())?;
    let metadata = metadata_from_info(&info);
    let streams = info.video_streams();
    let video = streams
        .iter()
        .find(|stream| !stream.is_image())
        .or_else(|| streams.first());
    let is_image = !streams.is_empty() && streams.iter().all(|stream| stream.is_image());
    let detected_media_type = match (is_image, video.is_some(), metadata.audio.is_some()) {
        (true, ..) => Some(MediaType::Image),
        (false, true, _) => Some(MediaType::Video),
        (false, false, true) => Some(MediaType::Audio),
        (false, false, false) => None,
    };
    let mime_type = mime_type_for_path(request.path());
    let media_type = detected_media_type.or(mime_type.and_then(media_type_for_mime));
    let size_bytes = std::fs::metadata(request.path())
        .map_err(|error| io_error(error.kind()))?
        .len();
    let duration = match media_type {
        Some(MediaType::Image) => None,
        Some(MediaType::Video) | Some(MediaType::Audio) | None => metadata.duration,
    };
    let mut facts = MediaFacts::new().with_size_bytes(size_bytes);
    if let Some(mime_type) = mime_type {
        facts = facts.with_mime_type(mime_type);
    }
    if let Some(media_type) = media_type {
        facts = facts.with_media_type(media_type);
    }
    if let Some(duration) = duration {
        facts = facts.with_duration(duration);
    }
    if let Some(video) = video {
        facts = facts.with_dimensions(stream_size(video, &info));
    }
    if let Some(frame_rate) = metadata.video.as_ref().and_then(|video| video.frame_rate) {
        facts = facts.with_frame_rate(frame_rate);
    }
    if let Some(audio) = metadata.audio.as_ref() {
        let mut audio_facts = AudioFacts::new();
        if let Some(sample_rate) = audio.sample_rate {
            audio_facts = audio_facts.with_sample_rate(sample_rate);
        }
        if let Some(channels) = audio.channels {
            audio_facts = audio_facts.with_channels(channels);
        }
        facts = facts.with_audio(audio_facts);
    }
    if request.requirements().frame_schedule() && media_type == Some(MediaType::Video) {
        facts = facts.with_frame_schedule(scan_frame_schedule(request.path(), duration, cancel)?);
    }
    Ok(facts)
}

fn finish_with_source_check<T>(
    path: &Path,
    stamp: SourceStamp,
    result: Result<T, PlaybackError>,
) -> Result<T, PlaybackError> {
    match source_stamp(path) {
        Ok(current) if current == stamp => result,
        Ok(_) => Err(PlaybackError::FileChanged),
        Err(error) => Err(error),
    }
}

fn stream_size(
    stream: &gstreamer_pbutils::DiscovererVideoInfo,
    info: &DiscovererInfo,
) -> PixelSize {
    let rotation = orientation_swaps(stream) || container_orientation_swaps(info);
    let width = display_width(stream);
    let height = stream.height();
    match rotation {
        true => PixelSize(height, width),
        false => PixelSize(width, height),
    }
}

fn scan_frame_schedule(
    path: &Path,
    duration: Option<Duration>,
    cancel: &CancellationToken,
) -> Result<FrameSchedule, PlaybackError> {
    if cancel.is_cancelled() {
        return Err(PlaybackError::Cancelled);
    }
    let pipeline = gst::Pipeline::new();
    let filesrc = gst::ElementFactory::make("filesrc")
        .build()
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let parsebin = gst::ElementFactory::make("parsebin")
        .build()
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let appsink = AppSink::builder()
        .max_buffers(8)
        .drop(false)
        .sync(false)
        .enable_last_sample(false)
        .build();
    let appsink_element = appsink.clone().upcast::<gst::Element>();
    filesrc.set_property("location", path.to_string_lossy().as_ref());
    pipeline
        .add_many([&filesrc, &parsebin, &appsink_element])
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    filesrc
        .link(&parsebin)
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let sink_pad = appsink
        .static_pad("sink")
        .ok_or(PlaybackError::BackendUnavailable)?;
    let link_error = Arc::new(Mutex::new(None));
    parsebin.connect_pad_added({
        let sink_pad = sink_pad.clone();
        let link_error = link_error.clone();
        move |_parsebin, pad| {
            if sink_pad.is_linked() {
                return;
            }
            let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
            let Some(structure) = caps.structure(0) else {
                return;
            };
            let name = structure.name();
            if !name.starts_with("video/") && !name.starts_with("image/") {
                return;
            }
            if pad.link(&sink_pad).is_err() {
                *link_error
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(PlaybackError::BackendUnavailable);
            }
        }
    });
    if pipeline.set_state(gst::State::Playing).is_err() {
        stop_pipeline(
            pipeline.upcast_ref::<gst::Element>(),
            "media.facts.teardown",
        );
        return Err(PlaybackError::Interrupted);
    }
    let result = collect_schedule_samples(&pipeline, &appsink, &link_error, path, duration, cancel);
    stop_pipeline(
        pipeline.upcast_ref::<gst::Element>(),
        "media.facts.teardown",
    );
    result
}

fn collect_schedule_samples(
    pipeline: &gst::Pipeline,
    appsink: &AppSink,
    link_error: &Mutex<Option<PlaybackError>>,
    path: &Path,
    duration: Option<Duration>,
    cancel: &CancellationToken,
) -> Result<FrameSchedule, PlaybackError> {
    let deadline = Instant::now() + FACTS_SCAN_TIMEOUT;
    let mut times = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        if let Some(error) = link_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            return Err(error);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(PlaybackError::TimedOut);
        }
        if let Some(sample) = appsink.try_pull_sample(clock(remaining.min(CONVERSION_WAIT))) {
            if let Some(buffer) = sample.buffer()
                && let Some(pts) = buffer.pts()
            {
                times.push(Duration::from(pts));
            }
            continue;
        }
        if appsink.is_eos() {
            if let Some(error) = poll_pipeline_error(pipeline, path) {
                return Err(error);
            }
            break;
        }
        if let Some(error) = poll_pipeline_error(pipeline, path) {
            return Err(error);
        }
    }
    let times = trim_frame_times_to_display(times, duration);
    FrameSchedule::from_presentation_times(times, duration).map_err(|_| PlaybackError::CorruptMedia)
}

fn poll_pipeline_error(pipeline: &gst::Pipeline, path: &Path) -> Option<PlaybackError> {
    let bus = pipeline.bus()?;
    let mut classified = None;
    while let Some(message) = bus.pop() {
        if let Some(error) = classify_bus_message(&message, None, path) {
            classified = Some(error);
        }
    }
    classified
}

struct Control {
    sink: PlaybackEventSink,
    live: Mutex<Option<Live>>,
    closing: Mutex<Option<SessionId>>,
}

struct Live {
    session: SessionId,
    shared: Arc<Session>,
}

impl Control {
    fn new(sink: PlaybackEventSink) -> Self {
        Self {
            sink,
            live: Mutex::new(None),
            closing: Mutex::new(None),
        }
    }

    fn emit(&self, event: PlaybackEvent) {
        if let PlaybackEvent::Closed(session) = &event {
            let mut closing = lock(&self.closing);
            if *closing == Some(*session) {
                *closing = None;
            }
        }
        (self.sink)(event);
    }
}

struct Session {
    inner: Mutex<SessionInner>,
    gate: Mutex<FrameGate>,
}

struct SessionInner {
    status: PlaybackStatus,
    revision: u64,
    position: Duration,
    metadata: Option<Arc<PlaybackMetadata>>,
    rate: PlaybackRate,
    volume: f32,
    muted: bool,
    looping: bool,
    error: Option<PlaybackError>,
}

struct FrameGate {
    epoch: u64,
    revision: u64,
    min_pts: Duration,
    last_pts: Option<Duration>,
    video_size: Option<PixelSize>,
}

impl Session {
    fn new(request: &OpenRequest) -> Self {
        Self {
            inner: Mutex::new(SessionInner {
                status: PlaybackStatus::Loading,
                revision: 0,
                position: Duration::ZERO,
                metadata: None,
                rate: PlaybackRate::Normal,
                volume: 1.0,
                muted: request.muted,
                looping: request.looping,
                error: None,
            }),
            gate: Mutex::new(FrameGate {
                epoch: 0,
                revision: 0,
                min_pts: Duration::ZERO,
                last_pts: None,
                video_size: request.video_size.filter(|size| size.0 > 0 && size.1 > 0),
            }),
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        let inner = lock(&self.inner);
        PlaybackSnapshot {
            status: inner.status,
            revision: inner.revision,
            position: inner.position,
            metadata: inner.metadata.clone(),
            rate: inner.rate,
            volume: inner.volume,
            muted: inner.muted,
            looping: inner.looping,
            buffering: false,
            error: inner.error.clone(),
        }
    }
}

enum PlaybackCommand {
    Open(SessionId, OpenRequest, Arc<Session>),
    Play(SessionId),
    Pause(SessionId),
    Seek(SessionId, u64, Duration, SeekMode),
    Step(SessionId, u64, FrameStep),
    SetRate(SessionId, PlaybackRate),
    SetVolume(SessionId, f32),
    SetMuted(SessionId, bool),
    SetLooping(SessionId, bool),
    SetVideoSize(SessionId, Option<PixelSize>),
    Close(SessionId),
}

struct GStreamerBackend {
    control: Arc<Control>,
    commands: Sender<PlaybackCommand>,
    extraction: Arc<ExtractionQueue>,
    wake: Sender<()>,
}

impl GStreamerBackend {
    fn session(&self, session: SessionId) -> Result<Arc<Session>, PlaybackError> {
        let live = lock(&self.control.live);
        live.as_ref()
            .filter(|live| live.session == session)
            .map(|live| live.shared.clone())
            .ok_or(PlaybackError::InvalidRequest)
    }

    fn dispatch(&self, command: PlaybackCommand) -> Result<(), PlaybackError> {
        self.commands
            .send(command)
            .map_err(|_| PlaybackError::BackendUnavailable)
    }

    fn emit_state(&self, session: SessionId, shared: &Session) {
        self.control
            .emit(PlaybackEvent::State(session, shared.snapshot()));
    }
}

impl PlaybackBackend for GStreamerBackend {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError> {
        if request.path.as_os_str().is_empty() {
            return Err(PlaybackError::InvalidRequest);
        }
        let shared = Arc::new(Session::new(&request));
        {
            let mut live = lock(&self.control.live);
            if live.is_some() || lock(&self.control.closing).is_some() {
                return Err(PlaybackError::Busy);
            }
            *live = Some(Live {
                session,
                shared: shared.clone(),
            });
        }
        self.emit_state(session, &shared);
        if let Err(error) = self.dispatch(PlaybackCommand::Open(session, request, shared)) {
            let mut live = lock(&self.control.live);
            if live
                .as_ref()
                .is_some_and(|current| current.session == session)
            {
                *live = None;
            }
            return Err(error);
        }
        Ok(())
    }

    fn play(&self, session: SessionId) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        {
            let mut inner = lock(&shared.inner);
            match inner.status {
                PlaybackStatus::Ready | PlaybackStatus::Paused => {
                    inner.status = PlaybackStatus::Playing;
                }
                PlaybackStatus::Ended => {
                    inner.status = PlaybackStatus::Playing;
                    inner.position = Duration::ZERO;
                }
                PlaybackStatus::Playing => return Ok(()),
                PlaybackStatus::Idle | PlaybackStatus::Loading | PlaybackStatus::Error => {
                    return Err(PlaybackError::InvalidRequest);
                }
            }
        }
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::Play(session))
    }

    fn pause(&self, session: SessionId) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        {
            let mut inner = lock(&shared.inner);
            match inner.status {
                PlaybackStatus::Playing => inner.status = PlaybackStatus::Paused,
                PlaybackStatus::Paused => return Ok(()),
                PlaybackStatus::Idle
                | PlaybackStatus::Loading
                | PlaybackStatus::Ready
                | PlaybackStatus::Ended
                | PlaybackStatus::Error => return Err(PlaybackError::InvalidRequest),
            }
        }
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::Pause(session))
    }

    fn seek(
        &self,
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    ) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        let duration = shared
            .snapshot()
            .metadata
            .and_then(|metadata| metadata.duration);
        {
            let mut inner = lock(&shared.inner);
            if revision <= inner.revision {
                return Ok(());
            }
            inner.revision = revision;
            inner.position = super::clamp_time(time, duration);
            if inner.status == PlaybackStatus::Ended {
                inner.status = PlaybackStatus::Paused;
            }
        }
        self.dispatch(PlaybackCommand::Seek(session, revision, time, mode))
    }

    fn step(
        &self,
        session: SessionId,
        revision: u64,
        step: FrameStep,
    ) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        {
            let mut inner = lock(&shared.inner);
            if revision <= inner.revision {
                return Ok(());
            }
            match inner.status {
                PlaybackStatus::Ready | PlaybackStatus::Playing | PlaybackStatus::Ended => {
                    inner.status = PlaybackStatus::Paused;
                }
                PlaybackStatus::Paused => {}
                PlaybackStatus::Idle | PlaybackStatus::Loading | PlaybackStatus::Error => {
                    return Err(PlaybackError::InvalidRequest);
                }
            }
            inner.revision = revision;
        }
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::Step(session, revision, step))
    }

    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        lock(&shared.inner).rate = rate;
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::SetRate(session, rate))
    }

    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError> {
        if !volume.is_finite() {
            return Err(PlaybackError::InvalidRequest);
        }
        let volume = volume.clamp(0.0, 1.0);
        let shared = self.session(session)?;
        lock(&shared.inner).volume = volume;
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::SetVolume(session, volume))
    }

    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        lock(&shared.inner).muted = muted;
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::SetMuted(session, muted))
    }

    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        lock(&shared.inner).looping = looping;
        self.emit_state(session, &shared);
        self.dispatch(PlaybackCommand::SetLooping(session, looping))
    }

    fn set_video_size(
        &self,
        session: SessionId,
        size: Option<PixelSize>,
    ) -> Result<(), PlaybackError> {
        let shared = self.session(session)?;
        let size = size.filter(|size| size.0 > 0 && size.1 > 0);
        lock(&shared.gate).video_size = size;
        self.dispatch(PlaybackCommand::SetVideoSize(session, size))
    }

    fn close(&self, session: SessionId) {
        let should_close = {
            let mut live = lock(&self.control.live);
            if live
                .as_ref()
                .is_some_and(|current| current.session == session)
            {
                *lock(&self.control.closing) = Some(session);
                live.take();
                true
            } else {
                false
            }
        };
        if !should_close {
            return;
        }
        if self.dispatch(PlaybackCommand::Close(session)).is_err() {
            let mut closing = lock(&self.control.closing);
            if *closing == Some(session) {
                *closing = None;
            }
        }
    }

    fn extract(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        if !super::valid_extraction_request(&request) {
            return Err(PlaybackError::InvalidRequest);
        }
        self.extraction.submit(id, path, request)?;
        self.wake
            .send(())
            .map_err(|_| PlaybackError::BackendUnavailable)
    }

    fn cancel_extraction(&self, id: ExtractionId) {
        self.extraction.cancel(id);
    }
}

fn run_playback_worker(commands: Receiver<PlaybackCommand>, control: Arc<Control>) {
    let mut active: Option<ActiveSession> = None;
    loop {
        let timeout = if active.is_some() {
            WORKER_POLL
        } else {
            Duration::from_secs(3600)
        };
        let command = match commands.recv_timeout(timeout) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(current) = active.take() {
                    current.teardown(&control);
                }
                break;
            }
        };
        if let Some(command) = command {
            handle_playback_command(&control, &mut active, command);
        }
        if let Some(current) = active.as_mut() {
            current.tick(&control);
        }
    }
}

fn handle_playback_command(
    control: &Control,
    active: &mut Option<ActiveSession>,
    command: PlaybackCommand,
) {
    match command {
        PlaybackCommand::Open(session, request, shared) => {
            if let Some(current) = active.take() {
                current.teardown(control);
            }
            *active = Some(ActiveSession::start(control, session, request, shared));
        }
        PlaybackCommand::Close(session) => {
            let current = active.take();
            match current {
                Some(current) if current.session == session => current.teardown(control),
                Some(current) => {
                    *active = Some(current);
                    control.emit(PlaybackEvent::Closed(session));
                }
                None => {
                    control.emit(PlaybackEvent::Closed(session));
                }
            }
        }
        PlaybackCommand::Play(session)
        | PlaybackCommand::Pause(session)
        | PlaybackCommand::Seek(session, ..)
        | PlaybackCommand::Step(session, ..)
        | PlaybackCommand::SetRate(session, ..)
        | PlaybackCommand::SetVolume(session, ..)
        | PlaybackCommand::SetMuted(session, ..)
        | PlaybackCommand::SetLooping(session, ..)
        | PlaybackCommand::SetVideoSize(session, ..) => {
            if let Some(current) = active.as_mut().filter(|current| current.session == session) {
                current.apply(control, command);
            }
        }
    }
}

struct ActiveSession {
    session: SessionId,
    path: PathBuf,
    shared: Arc<Session>,
    pipeline: Option<gst::Element>,
    bus: Option<gst::Bus>,
    capsfilter: Option<gst::Element>,
    audio_sink: Option<gst::Element>,
    appsink: Option<AppSink>,
    metadata: PlaybackMetadata,
    source_size: Option<PixelSize>,
    duration: Option<Duration>,
    frame_period: Duration,
    rate: f64,
    rate_setting: PlaybackRate,
    applied_rate: PlaybackRate,
    transport: Transport,
    pending: Option<PendingSeek>,
    queued: Option<SeekRequest>,
    eos: bool,
    rate_pending: bool,
    last_tick: Instant,
    stamp: Option<SourceStamp>,
    last_stamp_check: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Playing,
    Paused,
}

struct PendingSeek {
    revision: u64,
    target: Duration,
    mode: SeekMode,
    step: bool,
    seqnum: gst::Seqnum,
    started: Instant,
}

struct SeekRequest {
    revision: u64,
    target: Duration,
    mode: SeekMode,
    step: bool,
}

impl ActiveSession {
    fn start(
        control: &Control,
        session: SessionId,
        request: OpenRequest,
        shared: Arc<Session>,
    ) -> Self {
        let video_size = request.video_size.filter(|size| size.0 > 0 && size.1 > 0);
        let path = request.path.clone();
        let mut active = Self {
            session,
            path,
            shared,
            pipeline: None,
            bus: None,
            capsfilter: None,
            audio_sink: None,
            appsink: None,
            metadata: PlaybackMetadata::default(),
            source_size: None,
            duration: None,
            frame_period: DEFAULT_FRAME_PERIOD,
            rate: 1.0,
            rate_setting: PlaybackRate::Normal,
            applied_rate: PlaybackRate::Normal,
            transport: Transport::Paused,
            pending: None,
            queued: None,
            eos: false,
            rate_pending: false,
            last_tick: Instant::now(),
            stamp: None,
            last_stamp_check: Instant::now(),
        };
        match active.launch(control, &request, video_size) {
            Ok(()) => {}
            Err(error) => active.fail(control, error),
        }
        active
    }

    fn launch(
        &mut self,
        control: &Control,
        request: &OpenRequest,
        video_size: Option<PixelSize>,
    ) -> Result<(), PlaybackError> {
        let stamp = source_stamp(&request.path)?;
        let metadata = discover(&request.path)?;
        let source_size = metadata.video.as_ref().and_then(|video| video.size);
        let duration = metadata.duration;
        let frame_period = metadata
            .video
            .as_ref()
            .and_then(|video| video.frame_rate)
            .filter(|rate| *rate > 0.0)
            .and_then(|rate| Duration::try_from_secs_f64(1.0 / rate).ok())
            .filter(|period| !period.is_zero())
            .unwrap_or(DEFAULT_FRAME_PERIOD);
        let uri = file_uri(&request.path)?;
        let playbin = gst::ElementFactory::make("playbin")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        playbin.set_property("uri", uri.as_str());
        playbin.set_property_from_str("flags", playback_flags(&metadata));
        let mut capsfilter = None;
        let mut appsink = None;
        if metadata.video.is_some() {
            let callbacks = video_callbacks(control.sink.clone(), &self.shared, self.session);
            let sink = video_appsink(callbacks);
            let caps = frame_caps(output_caps(source_size, video_size))?;
            let (bin, filter) = build_sink_bin(DecodeKind::Video, &sink, caps)?;
            playbin.set_property("video-sink", &bin);
            capsfilter = Some(filter);
            appsink = Some(sink);
        }
        let audio_sink = if metadata.audio.is_some() {
            let sink = audio_sink_element()?;
            playbin.set_property("audio-sink", &sink);
            if let Ok(filter) = gst::ElementFactory::make("scaletempo").build() {
                playbin.set_property("audio-filter", &filter);
            }
            Some(sink)
        } else {
            None
        };
        let snapshot = self.shared.snapshot();
        playbin.set_property("volume", f64::from(snapshot.volume));
        playbin.set_property("mute", snapshot.muted);
        let bus = playbin.bus().ok_or(PlaybackError::BackendUnavailable)?;
        playbin
            .set_state(gst::State::Paused)
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let (result, state, _) = playbin.state(Some(clock(STATE_TIMEOUT)));
        if result.is_err() || state != gst::State::Paused {
            let error = read_bus_error(
                &bus,
                audio_sink.as_ref(),
                &request.path,
                PlaybackError::TimedOut,
            );
            if playbin.set_state(gst::State::Null).is_err() {
                logging::debug!(
                    state = "failed",
                    "error.code" = "media.playback.teardown",
                    "playback pipeline teardown failed after open"
                );
            }
            return Err(error);
        }
        while bus.pop().is_some() {}
        self.pipeline = Some(playbin);
        self.bus = Some(bus);
        self.capsfilter = capsfilter;
        self.audio_sink = audio_sink;
        self.appsink = appsink;
        self.metadata = metadata;
        self.source_size = source_size;
        self.duration = duration;
        self.frame_period = frame_period;
        self.stamp = Some(stamp);
        {
            let mut inner = lock(&self.shared.inner);
            inner.status = PlaybackStatus::Ready;
            inner.position = Duration::ZERO;
            inner.metadata = Some(Arc::new(self.metadata.clone()));
        }
        self.last_tick = Instant::now();
        control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
        Ok(())
    }

    fn fail(&mut self, control: &Control, error: PlaybackError) {
        self.release_resources();
        self.pending = None;
        self.queued = None;
        self.eos = false;
        self.rate_pending = false;
        {
            let mut inner = lock(&self.shared.inner);
            inner.status = PlaybackStatus::Error;
            inner.error = Some(error);
        }
        control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
    }

    fn release_resources(&mut self) {
        if let Some(pipeline) = self.pipeline.take() {
            stop_pipeline(&pipeline, "media.playback.teardown");
        }
        self.bus = None;
        self.capsfilter = None;
        self.audio_sink = None;
        if let Some(appsink) = self.appsink.take() {
            appsink.set_callbacks(AppSinkCallbacks::builder().build());
        }
    }

    fn teardown(mut self, control: &Control) {
        self.release_resources();
        lock(&self.shared.inner).status = PlaybackStatus::Idle;
        control.emit(PlaybackEvent::Closed(self.session));
    }

    fn verify_source(&mut self, control: &Control) -> bool {
        let Some(expected) = self.stamp else {
            return true;
        };
        match source_stamp(&self.path) {
            Ok(current) if current == expected => true,
            Ok(_) => {
                self.fail(control, PlaybackError::FileChanged);
                false
            }
            Err(error) => {
                self.fail(control, error);
                false
            }
        }
    }

    fn apply(&mut self, control: &Control, command: PlaybackCommand) {
        match command {
            PlaybackCommand::Play(..) => self.play(control),
            PlaybackCommand::Pause(..) => self.pause(control),
            PlaybackCommand::Seek(_, revision, time, mode) => {
                self.seek(control, revision, time, mode)
            }
            PlaybackCommand::Step(_, revision, step) => self.step(control, revision, step),
            PlaybackCommand::SetRate(_, rate) => self.set_rate(control, rate),
            PlaybackCommand::SetVolume(_, volume) => self.set_volume(volume),
            PlaybackCommand::SetMuted(_, muted) => self.set_muted(muted),
            PlaybackCommand::SetLooping(_, looping) => self.set_looping(looping),
            PlaybackCommand::SetVideoSize(_, size) => self.set_video_size(size),
            PlaybackCommand::Open(..) | PlaybackCommand::Close(..) => {}
        }
    }

    fn play(&mut self, control: &Control) {
        if self.pipeline.is_none() || !self.verify_source(control) {
            return;
        }
        self.transport = Transport::Playing;
        if self.eos {
            self.eos = false;
            if let Err(error) = self.restart(control) {
                self.fail(control, error);
            }
            return;
        }
        if self.pending.is_some() {
            return;
        }
        self.change_transport_state(control);
    }

    fn pause(&mut self, control: &Control) {
        if self.pipeline.is_none() {
            return;
        }
        self.transport = Transport::Paused;
        if self.pending.is_some() {
            return;
        }
        self.change_transport_state(control);
        self.refresh_position();
    }

    fn restart(&mut self, control: &Control) -> Result<(), PlaybackError> {
        {
            let mut gate = lock(&self.shared.gate);
            gate.epoch = gate.epoch.wrapping_add(1);
            gate.min_pts = Duration::ZERO;
            gate.last_pts = None;
        }
        self.send_seek(Duration::ZERO, SeekMode::Accurate)?;
        self.change_transport_state(control);
        Ok(())
    }

    fn seek(&mut self, control: &Control, revision: u64, time: Duration, mode: SeekMode) {
        let target = super::clamp_time(time, self.duration);
        self.eos = false;
        self.issue(
            control,
            SeekRequest {
                revision,
                target,
                mode,
                step: false,
            },
        );
    }

    fn issue(&mut self, control: &Control, request: SeekRequest) {
        if self.pending.is_some() {
            self.queued = Some(request);
            return;
        }
        {
            let mut gate = lock(&self.shared.gate);
            gate.epoch = gate.epoch.wrapping_add(1);
            gate.revision = request.revision;
            gate.last_pts = None;
            gate.min_pts = match (request.mode, request.step) {
                (SeekMode::Accurate, true) => request.target,
                (SeekMode::Accurate, false) => request.target.saturating_sub(self.frame_period),
                (SeekMode::Keyframe, _) => Duration::ZERO,
            };
        }
        match self.send_seek(request.target, request.mode) {
            Ok(seqnum) => {
                self.pending = Some(PendingSeek {
                    revision: request.revision,
                    target: request.target,
                    mode: request.mode,
                    step: request.step,
                    seqnum,
                    started: Instant::now(),
                });
            }
            Err(error) => {
                control.emit(PlaybackEvent::SeekFailed {
                    session: self.session,
                    revision: request.revision,
                    error,
                });
            }
        }
    }

    fn step(&mut self, control: &Control, revision: u64, step: FrameStep) {
        let anchor = {
            let gate = lock(&self.shared.gate);
            gate.last_pts
                .unwrap_or_else(|| lock(&self.shared.inner).position)
        };
        self.transport = Transport::Paused;
        self.change_transport_state(control);
        if self.pipeline.is_none() {
            return;
        }
        let cancelled = AtomicBool::new(false);
        let position = match find_step_target(
            &self.path,
            self.source_size,
            anchor,
            step,
            self.duration,
            &cancelled,
        ) {
            Ok(position) => position,
            Err(error) => {
                control.emit(PlaybackEvent::SeekFailed {
                    session: self.session,
                    revision,
                    error,
                });
                return;
            }
        };
        let position = match self.duration {
            Some(duration) => position.min(duration),
            None => position,
        };
        self.eos = false;
        self.issue(
            control,
            SeekRequest {
                revision,
                target: position,
                mode: SeekMode::Accurate,
                step: true,
            },
        );
    }

    fn send_seek(&self, target: Duration, mode: SeekMode) -> Result<gst::Seqnum, PlaybackError> {
        let Some(pipeline) = self.pipeline.as_ref() else {
            return Err(PlaybackError::InvalidRequest);
        };
        let flags = match mode {
            SeekMode::Accurate => gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            SeekMode::Keyframe => {
                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_NEAREST
            }
        };
        let seqnum = gst::Seqnum::next();
        let event = gst::event::Seek::builder(
            self.rate,
            flags,
            gst::SeekType::Set,
            clock(target),
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )
        .seqnum(seqnum)
        .build();
        if !pipeline.send_event(event) {
            return Err(PlaybackError::Interrupted);
        }
        Ok(seqnum)
    }

    fn change_transport_state(&mut self, control: &Control) {
        let Some(pipeline) = self.pipeline.as_ref() else {
            return;
        };
        let state = match self.transport {
            Transport::Playing => gst::State::Playing,
            Transport::Paused => gst::State::Paused,
        };
        if pipeline.set_state(state).is_err() {
            let error = self.read_error();
            self.fail(control, error);
        }
    }

    fn set_rate(&mut self, control: &Control, rate: PlaybackRate) {
        self.rate = rate_value(rate);
        self.rate_setting = rate;
        if self.pending.is_some() {
            self.rate_pending = true;
            return;
        }
        self.apply_rate(control);
    }

    fn apply_rate(&mut self, control: &Control) {
        let Some(pipeline) = self.pipeline.as_ref() else {
            return;
        };
        let position = self
            .query_position()
            .unwrap_or_else(|| lock(&self.shared.inner).position);
        let event = gst::event::Seek::builder(
            self.rate,
            gst::SeekFlags::empty(),
            gst::SeekType::Set,
            clock(position),
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )
        .seqnum(gst::Seqnum::next())
        .build();
        if pipeline.send_event(event) {
            self.applied_rate = self.rate_setting;
            lock(&self.shared.gate).last_pts = None;
        } else {
            self.rate = rate_value(self.applied_rate);
            self.rate_setting = self.applied_rate;
            lock(&self.shared.inner).rate = self.applied_rate;
            control.emit(PlaybackEvent::CommandFailed(
                self.session,
                PlaybackError::RateUnavailable,
            ));
            control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
        }
    }

    fn set_volume(&mut self, volume: f32) {
        if let Some(pipeline) = self.pipeline.as_ref() {
            pipeline.set_property("volume", f64::from(volume));
        }
    }

    fn set_muted(&mut self, muted: bool) {
        if let Some(pipeline) = self.pipeline.as_ref() {
            pipeline.set_property("mute", muted);
        }
    }

    fn set_looping(&mut self, looping: bool) {
        lock(&self.shared.inner).looping = looping;
    }

    fn set_video_size(&mut self, size: Option<PixelSize>) {
        let Some(size) = size else {
            return;
        };
        let Some(capsfilter) = self.capsfilter.as_ref() else {
            return;
        };
        let Ok(caps) = frame_caps(output_caps(self.source_size, Some(size))) else {
            return;
        };
        capsfilter.set_property("caps", caps);
    }

    fn tick(&mut self, control: &Control) {
        let Some(bus) = self.bus.clone() else {
            return;
        };
        while self.pipeline.is_some() {
            let Some(message) = bus.pop() else {
                break;
            };
            self.handle_message(control, &message);
        }
        if self.pipeline.is_none() {
            return;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.started.elapsed() >= SEEK_TIMEOUT)
            && let Some(pending) = self.pending.take()
        {
            control.emit(PlaybackEvent::SeekFailed {
                session: self.session,
                revision: pending.revision,
                error: PlaybackError::TimedOut,
            });
            self.change_transport_state(control);
            if self.rate_pending {
                self.rate_pending = false;
                self.apply_rate(control);
            }
            if let Some(request) = self.queued.take() {
                self.issue(control, request);
            }
        }
        if self.last_stamp_check.elapsed() >= SOURCE_CHECK_INTERVAL {
            self.last_stamp_check = Instant::now();
            if !self.verify_source(control) {
                return;
            }
        }
        if self.transport == Transport::Playing
            && self.pending.is_none()
            && self.last_tick.elapsed() >= POSITION_TICK
            && lock(&self.shared.inner).status == PlaybackStatus::Playing
        {
            self.refresh_position();
            self.last_tick = Instant::now();
            control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
        }
    }

    fn handle_message(&mut self, control: &Control, message: &gst::Message) {
        match message.view() {
            gst::MessageView::Error(error) => {
                let classified = classify_error(
                    &error.error(),
                    error.src(),
                    self.audio_sink.as_ref(),
                    &self.path,
                );
                self.fail(control, classified);
            }
            gst::MessageView::Element(..) => {
                if let Some(error) = classify_missing_plugin(message) {
                    self.fail(control, error);
                }
            }
            gst::MessageView::Eos(..) => self.handle_eos(control),
            gst::MessageView::AsyncDone(..) => self.handle_async_done(control, message.seqnum()),
            _ => {}
        }
    }

    fn handle_eos(&mut self, control: &Control) {
        if let Some(pending) = self.pending.take() {
            let position = self.duration.unwrap_or(pending.target);
            if let Some(request) = self.queued.take() {
                lock(&self.shared.inner).position = position;
                control.emit(PlaybackEvent::Seeked {
                    session: self.session,
                    revision: pending.revision,
                    position,
                });
                if self.rate_pending {
                    self.rate_pending = false;
                    self.apply_rate(control);
                }
                self.eos = false;
                self.issue(control, request);
                return;
            }
            self.eos = true;
            self.transport = Transport::Paused;
            {
                let mut inner = lock(&self.shared.inner);
                inner.status = PlaybackStatus::Ended;
                inner.position = position;
            }
            control.emit(PlaybackEvent::Seeked {
                session: self.session,
                revision: pending.revision,
                position,
            });
            if self.rate_pending {
                self.rate_pending = false;
                self.apply_rate(control);
            }
            control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
            return;
        }
        let looping = lock(&self.shared.inner).looping;
        if looping && self.duration.is_some_and(|duration| !duration.is_zero()) {
            {
                let mut gate = lock(&self.shared.gate);
                gate.epoch = gate.epoch.wrapping_add(1);
                gate.min_pts = Duration::ZERO;
                gate.last_pts = None;
            }
            if let Err(error) = self.send_seek(Duration::ZERO, SeekMode::Accurate) {
                self.fail(control, error);
                return;
            }
            self.transport = Transport::Playing;
            return;
        }
        self.eos = true;
        self.transport = Transport::Paused;
        let position = self.duration.unwrap_or_default();
        {
            let mut inner = lock(&self.shared.inner);
            inner.status = PlaybackStatus::Ended;
            inner.position = position;
        }
        control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
    }

    fn handle_async_done(&mut self, control: &Control, seqnum: gst::Seqnum) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let observed = self.query_position().unwrap_or(pending.target);
        let plausible = seqnum == pending.seqnum
            || match pending.mode {
                SeekMode::Accurate => {
                    observed.saturating_add(SEEK_ACK_TOLERANCE) >= pending.target
                        && observed <= pending.target.saturating_add(SEEK_ACK_TOLERANCE)
                }
                SeekMode::Keyframe => observed <= pending.target.saturating_add(SEEK_ACK_TOLERANCE),
            };
        if !plausible {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        let position = match pending.mode {
            SeekMode::Accurate => pending.target,
            SeekMode::Keyframe => super::clamp_time(observed, self.duration),
        };
        {
            let mut gate = lock(&self.shared.gate);
            gate.last_pts = None;
            if pending.step {
                gate.min_pts = pending.target;
            }
        }
        lock(&self.shared.inner).position = position;
        if pending.step {
            control.emit(PlaybackEvent::State(self.session, self.shared.snapshot()));
        }
        control.emit(PlaybackEvent::Seeked {
            session: self.session,
            revision: pending.revision,
            position,
        });
        self.change_transport_state(control);
        if self.rate_pending {
            self.rate_pending = false;
            self.apply_rate(control);
        }
        if let Some(request) = self.queued.take() {
            self.issue(control, request);
        }
    }

    fn refresh_position(&mut self) {
        if let Some(position) = self.query_position() {
            lock(&self.shared.inner).position = position;
        }
    }

    fn query_position(&self) -> Option<Duration> {
        self.pipeline
            .as_ref()
            .and_then(|pipeline| pipeline.query_position::<gst::ClockTime>())
            .map(Duration::from)
    }

    fn read_error(&self) -> PlaybackError {
        match self.bus.as_ref() {
            Some(bus) => read_bus_error(
                bus,
                self.audio_sink.as_ref(),
                &self.path,
                PlaybackError::Interrupted,
            ),
            None => PlaybackError::Interrupted,
        }
    }
}

fn video_appsink(callbacks: AppSinkCallbacks) -> AppSink {
    AppSink::builder()
        .max_buffers(1)
        .drop(true)
        .sync(true)
        .enable_last_sample(false)
        .callbacks(callbacks)
        .build()
}

fn video_callbacks(
    sink: PlaybackEventSink,
    shared: &Arc<Session>,
    session: SessionId,
) -> AppSinkCallbacks {
    AppSinkCallbacks::builder()
        .new_sample({
            let sink = sink.clone();
            let shared = shared.clone();
            move |appsink| {
                if let Ok(sample) = appsink.pull_sample() {
                    publish_video_sample(&sink, &shared, session, &sample);
                }
                Ok(gst::FlowSuccess::Ok)
            }
        })
        .new_preroll({
            let sink = sink.clone();
            let shared = shared.clone();
            move |appsink| {
                if let Ok(sample) = appsink.pull_preroll() {
                    publish_video_sample(&sink, &shared, session, &sample);
                }
                Ok(gst::FlowSuccess::Ok)
            }
        })
        .build()
}

fn publish_video_sample(
    sink: &PlaybackEventSink,
    shared: &Session,
    session: SessionId,
    sample: &gst::Sample,
) {
    let (target, epoch) = {
        let gate = lock(&shared.gate);
        (gate.video_size, gate.epoch)
    };
    let Some(target) = target else {
        return;
    };
    let Some(raw) = raw_frame(sample) else {
        return;
    };
    if raw.size.0 > target.0 || raw.size.1 > target.1 {
        return;
    }
    let frame = match BgraFrame::new(raw.size, raw.bytes) {
        Ok(frame) => frame,
        Err(_) => return,
    };
    let revision = {
        let mut gate = lock(&shared.gate);
        if gate.epoch != epoch {
            return;
        }
        if raw.pts < gate.min_pts {
            return;
        }
        if gate.last_pts.is_some_and(|last| raw.pts <= last) {
            return;
        }
        gate.last_pts = Some(raw.pts);
        gate.revision
    };
    (sink)(PlaybackEvent::Frame {
        session,
        revision,
        pts: raw.pts,
        pixels: VideoPixels::Bgra(frame),
    });
}

struct RawFrame {
    pts: Duration,
    size: PixelSize,
    bytes: Vec<u8>,
}

fn raw_frame(sample: &gst::Sample) -> Option<RawFrame> {
    let caps = sample.caps()?;
    let buffer = sample.buffer()?;
    let pts = buffer.pts()?;
    let info = gst_video::VideoInfo::from_caps(caps).ok()?;
    let bytes = copy_bgra_rows(&info, buffer)?;
    Some(RawFrame {
        pts: Duration::from(pts),
        size: PixelSize(info.width(), info.height()),
        bytes,
    })
}

fn copy_bgra_rows(info: &gst_video::VideoInfo, buffer: &gst::BufferRef) -> Option<Vec<u8>> {
    let width = usize::try_from(info.width()).ok()?;
    let height = usize::try_from(info.height()).ok()?;
    let row = width.checked_mul(4)?;
    let length = row.checked_mul(height)?;
    if width == 0 || height == 0 || length > MAX_FRAME_BYTES {
        return None;
    }
    let stride = info.stride().first().copied()?;
    let offset = info.offset().first().copied()?;
    let stride_size = stride.unsigned_abs() as usize;
    if stride_size < row {
        return None;
    }
    let map = buffer.map_readable().ok()?;
    let data: &[u8] = &map;
    let mut bytes = vec![0u8; length];
    for y in 0..height {
        let row_offset = y.checked_mul(stride_size)?;
        let start = if stride < 0 {
            offset.checked_sub(row_offset)?
        } else {
            offset.checked_add(row_offset)?
        };
        let source = data.get(start..start.checked_add(row)?)?;
        let target = y.checked_mul(row)?;
        let destination = bytes.get_mut(target..target.checked_add(row)?)?;
        destination.copy_from_slice(source);
        for pixel in destination.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    Some(bytes)
}

#[derive(Clone, Copy)]
enum OutputCaps {
    Fixed(PixelSize),
    Ranged(PixelSize),
}

fn output_caps(source: Option<PixelSize>, target: Option<PixelSize>) -> OutputCaps {
    let PixelSize(width, height) = target.unwrap_or(PixelSize(MAX_FRAME_WIDTH, MAX_FRAME_HEIGHT));
    fitted_caps(
        source,
        PixelSize(width.min(MAX_FRAME_WIDTH), height.min(MAX_FRAME_HEIGHT)),
    )
}

fn fitted_caps(source: Option<PixelSize>, target: PixelSize) -> OutputCaps {
    match source {
        Some(source) => OutputCaps::Fixed(fitted_size(source, target)),
        None => OutputCaps::Ranged(PixelSize(target.0.max(1), target.1.max(1))),
    }
}

fn fitted_size(source: PixelSize, target: PixelSize) -> PixelSize {
    let max_width = target.0.max(1);
    let max_height = target.1.max(1);
    let width_scale = f64::from(max_width) / f64::from(source.0.max(1));
    let height_scale = f64::from(max_height) / f64::from(source.1.max(1));
    let scale = f64::min(width_scale, height_scale).min(1.0);
    let width = (f64::from(source.0) * scale).round() as u32;
    let height = (f64::from(source.1) * scale).round() as u32;
    PixelSize(width.clamp(1, max_width), height.clamp(1, max_height))
}

fn frame_caps(output: OutputCaps) -> Result<gst::Caps, PlaybackError> {
    let description = match output {
        OutputCaps::Fixed(size) => format!(
            "video/x-raw,format=BGRA,width={},height={},pixel-aspect-ratio=1/1",
            size.0, size.1
        ),
        OutputCaps::Ranged(size) => format!(
            "video/x-raw,format=BGRA,width=[1,{}],height=[1,{}],pixel-aspect-ratio=1/1",
            size.0, size.1
        ),
    };
    description
        .parse::<gst::Caps>()
        .map_err(|_| PlaybackError::InvalidRequest)
}

fn audio_caps() -> gst::Caps {
    gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field("layout", "interleaved")
        .build()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecodeKind {
    Video,
    Audio,
}

fn build_sink_bin(
    kind: DecodeKind,
    appsink: &AppSink,
    caps: gst::Caps,
) -> Result<(gst::Bin, gst::Element), PlaybackError> {
    let converter_name = match kind {
        DecodeKind::Video => "videoconvert",
        DecodeKind::Audio => "audioconvert",
    };
    let converter = gst::ElementFactory::make(converter_name)
        .build()
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let capsfilter = gst::ElementFactory::make("capsfilter")
        .build()
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    capsfilter.set_property("caps", caps);
    let mut chain = vec![converter];
    match kind {
        DecodeKind::Video => {
            if let Ok(videoflip) = gst::ElementFactory::make("videoflip").build() {
                videoflip.set_property("video-direction", gst_video::VideoOrientationMethod::Auto);
                chain.push(videoflip);
            }
            chain.push(
                gst::ElementFactory::make("videoscale")
                    .build()
                    .map_err(|_| PlaybackError::BackendUnavailable)?,
            );
        }
        DecodeKind::Audio => chain.push(
            gst::ElementFactory::make("audioresample")
                .build()
                .map_err(|_| PlaybackError::BackendUnavailable)?,
        ),
    }
    chain.push(capsfilter.clone());
    chain.push(appsink.clone().upcast::<gst::Element>());
    let bin = gst::Bin::new();
    bin.add_many(chain.iter())
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    gst::Element::link_many(chain.iter()).map_err(|_| PlaybackError::BackendUnavailable)?;
    let target = chain
        .first()
        .and_then(|element| element.static_pad("sink"))
        .ok_or(PlaybackError::BackendUnavailable)?;
    let ghost =
        gst::GhostPad::with_target(&target).map_err(|_| PlaybackError::BackendUnavailable)?;
    bin.add_pad(&ghost)
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    Ok((bin, capsfilter))
}

fn audio_sink_element() -> Result<gst::Element, PlaybackError> {
    let name = std::env::var(AUDIO_SINK_ENV)
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT_AUDIO_SINK.to_owned());
    let sink = gst::ElementFactory::make(name.as_str())
        .build()
        .map_err(|_| PlaybackError::OutputUnavailable)?;
    if sink.find_property("sync").is_some() {
        sink.set_property("sync", true);
    }
    Ok(sink)
}

fn playback_flags(metadata: &PlaybackMetadata) -> &'static str {
    match (metadata.video.is_some(), metadata.audio.is_some()) {
        (true, true) => "audio+video+soft-volume",
        (true, false) => "video",
        (false, true) => "audio+soft-volume",
        (false, false) => "soft-volume",
    }
}

fn file_uri(path: &Path) -> Result<gst::glib::GString, PlaybackError> {
    gst::glib::filename_to_uri(path, None).map_err(|_| file_error(path))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SourceStamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: Option<SystemTime>,
}

fn io_error(kind: ErrorKind) -> PlaybackError {
    match kind {
        ErrorKind::NotFound => PlaybackError::FileMissing,
        ErrorKind::PermissionDenied => PlaybackError::PermissionDenied,
        _ => PlaybackError::CorruptMedia,
    }
}

fn source_stamp(path: &Path) -> Result<SourceStamp, PlaybackError> {
    let metadata = std::fs::metadata(path).map_err(|error| io_error(error.kind()))?;
    Ok(SourceStamp {
        device: metadata.dev(),
        inode: metadata.ino(),
        length: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

fn file_error(path: &Path) -> PlaybackError {
    match std::fs::metadata(path) {
        Ok(..) => PlaybackError::CorruptMedia,
        Err(error) => io_error(error.kind()),
    }
}

fn discover(path: &Path) -> Result<PlaybackMetadata, PlaybackError> {
    let info = discover_info(path)?;
    if info.result() == DiscovererResult::MissingPlugins {
        return Err(PlaybackError::UnsupportedCodec);
    }
    Ok(metadata_from_info(&info))
}

fn discover_info(path: &Path) -> Result<DiscovererInfo, PlaybackError> {
    let uri = file_uri(path)?;
    let discoverer = Discoverer::new(gst::ClockTime::from_seconds(DISCOVERY_TIMEOUT_SECONDS))
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let info = discoverer
        .discover_uri(uri.as_str())
        .map_err(|error| classify_glib_error(&error, path))?;
    match info.result() {
        DiscovererResult::Ok | DiscovererResult::MissingPlugins => {}
        DiscovererResult::Timeout => return Err(PlaybackError::TimedOut),
        DiscovererResult::Busy => return Err(PlaybackError::Busy),
        DiscovererResult::UriInvalid | DiscovererResult::Error => return Err(file_error(path)),
        _ => return Err(PlaybackError::CorruptMedia),
    }
    Ok(info)
}

fn metadata_from_info(info: &DiscovererInfo) -> PlaybackMetadata {
    let duration = info.duration().map(Duration::from);
    let video = info
        .video_streams()
        .into_iter()
        .find(|stream| !stream.is_image())
        .map(|stream| {
            let size = stream_size(&stream, info);
            let frame_rate = {
                let rate = stream.framerate();
                if rate.denom() > 0 && rate.numer() > 0 {
                    Some(f64::from(rate.numer()) / f64::from(rate.denom()))
                } else {
                    None
                }
            };
            VideoMetadata {
                size: Some(size),
                frame_rate,
                codec: codec_name(&stream),
            }
        });
    let audio = info
        .audio_streams()
        .into_iter()
        .next()
        .map(|stream| AudioMetadata {
            sample_rate: Some(stream.sample_rate()),
            channels: u16::try_from(stream.channels()).ok(),
            codec: codec_name(&stream),
        });
    PlaybackMetadata {
        duration,
        video,
        audio,
    }
}

fn display_width(stream: &gstreamer_pbutils::DiscovererVideoInfo) -> u32 {
    let par = stream.par();
    if par.numer() > 0 && par.denom() > 0 {
        let width = u64::from(stream.width()) * u64::from(par.numer() as u32);
        let width = width / u64::from(par.denom() as u32);
        u32::try_from(width).unwrap_or(u32::MAX).max(1)
    } else {
        stream.width().max(1)
    }
}

fn orientation_swaps<O>(stream: &O) -> bool
where
    O: IsA<gstreamer_pbutils::DiscovererStreamInfo>,
{
    stream.tags().as_ref().is_some_and(orientation_tags_swap)
}

fn orientation_tags_swap(tags: &gst::TagList) -> bool {
    let Some(value) = tags.get::<gst::tags::ImageOrientation>() else {
        return false;
    };
    matches!(
        value.get(),
        "rotate-90" | "rotate-270" | "flip-rotate-90" | "flip-rotate-270"
    )
}

#[expect(
    deprecated,
    reason = "GStreamer 1.20 deprecates the only accessor for container-level orientation tags"
)]
fn container_orientation_swaps(info: &gstreamer_pbutils::DiscovererInfo) -> bool {
    info.tags().as_ref().is_some_and(orientation_tags_swap)
}

fn codec_name<O>(stream: &O) -> Option<String>
where
    O: IsA<gstreamer_pbutils::DiscovererStreamInfo>,
{
    let caps = stream.caps()?;
    let structure = caps.structure(0)?;
    let name = structure.name().as_str();
    let codec = name
        .rsplit_once('/')
        .map_or_else(|| name.to_owned(), |(_, codec)| codec.to_owned());
    Some(
        codec
            .trim_start_matches("x-")
            .trim_start_matches('-')
            .to_owned(),
    )
}

fn classify_glib_error(error: &gst::glib::Error, path: &Path) -> PlaybackError {
    classify_error(error, None, None, path)
}

fn classify_error(
    error: &gst::glib::Error,
    source: Option<&gst::Object>,
    audio_sink: Option<&gst::Element>,
    path: &Path,
) -> PlaybackError {
    let element = source.and_then(|object| object.downcast_ref::<gst::Element>());
    let audio_error = matches!(
        (element, audio_sink),
        (Some(element), Some(audio_sink)) if element_within(element, audio_sink)
    );
    if audio_error {
        return PlaybackError::OutputUnavailable;
    }
    if let Some(gst::CoreError::MissingPlugin) = error.kind::<gst::CoreError>() {
        return PlaybackError::UnsupportedCodec;
    }
    if let Some(gst::CoreError::StateChange) = error.kind::<gst::CoreError>() {
        return file_error(path);
    }
    if let Some(stream) = error.kind::<gst::StreamError>() {
        match stream {
            gst::StreamError::CodecNotFound => return PlaybackError::UnsupportedCodec,
            _ => return PlaybackError::CorruptMedia,
        }
    }
    if let Some(resource) = error.kind::<gst::ResourceError>() {
        match resource {
            gst::ResourceError::NotAuthorized => return PlaybackError::PermissionDenied,
            gst::ResourceError::NotFound
            | gst::ResourceError::OpenRead
            | gst::ResourceError::Read
            | gst::ResourceError::Seek
            | gst::ResourceError::OpenWrite
            | gst::ResourceError::OpenReadWrite
            | gst::ResourceError::Write
            | gst::ResourceError::Close
            | gst::ResourceError::Sync
            | gst::ResourceError::Settings
            | gst::ResourceError::NoSpaceLeft
            | gst::ResourceError::Busy => return file_error(path),
            _ => {}
        }
    }
    file_error(path)
}

fn classify_missing_plugin(message: &gst::MessageRef) -> Option<PlaybackError> {
    if !gstreamer_pbutils::MissingPluginMessage::is(message) {
        return None;
    }
    let kind = message
        .structure()
        .and_then(|structure| structure.get::<&str>("type").ok())
        .unwrap_or_default()
        .to_lowercase();
    let detail = gstreamer_pbutils::MissingPluginMessage::parse(message)
        .map(|missing| missing.description().to_lowercase())
        .unwrap_or_default();
    let decoder = kind.contains("decoder")
        || kind.contains("demuxer")
        || kind.contains("depayloader")
        || kind.contains("parser")
        || detail.contains("decoder")
        || detail.contains("demuxer")
        || detail.contains("depayloader")
        || detail.contains("parser");
    if decoder {
        Some(PlaybackError::UnsupportedCodec)
    } else if kind.contains("audio") || detail.contains("audio") || detail.contains("sink") {
        Some(PlaybackError::OutputUnavailable)
    } else {
        Some(PlaybackError::MissingPlugin)
    }
}

fn classify_bus_message(
    message: &gst::MessageRef,
    audio_sink: Option<&gst::Element>,
    path: &Path,
) -> Option<PlaybackError> {
    match message.view() {
        gst::MessageView::Error(error) => Some(classify_error(
            &error.error(),
            error.src(),
            audio_sink,
            path,
        )),
        gst::MessageView::Element(..) => classify_missing_plugin(message),
        _ => None,
    }
}

fn read_bus_error(
    bus: &gst::Bus,
    audio_sink: Option<&gst::Element>,
    path: &Path,
    fallback: PlaybackError,
) -> PlaybackError {
    let mut classified = None;
    while let Some(message) = bus.pop() {
        if let Some(error) = classify_bus_message(&message, audio_sink, path) {
            classified = Some(error);
        }
    }
    classified.unwrap_or(fallback)
}

fn element_within(element: &gst::Element, ancestor: &gst::Element) -> bool {
    let mut current = Some(element.clone());
    while let Some(node) = current {
        if &node == ancestor {
            return true;
        }
        current = node
            .parent()
            .and_then(|parent| parent.downcast::<gst::Element>().ok());
    }
    false
}

fn clock(time: Duration) -> gst::ClockTime {
    gst::ClockTime::from_nseconds(u64::try_from(time.as_nanos()).unwrap_or(u64::MAX))
}

fn stop_pipeline(pipeline: &gst::Element, code: &'static str) {
    if pipeline.set_state(gst::State::Null).is_err() {
        logging::debug!(
            state = "failed",
            "error.code" = code,
            "pipeline teardown failed"
        );
        return;
    }
    let (result, state, _) = pipeline.state(Some(clock(STATE_TIMEOUT)));
    if result.is_err() || state != gst::State::Null {
        logging::debug!(
            state = "failed",
            "error.code" = code,
            "pipeline did not reach the null state"
        );
    }
}

fn rate_value(rate: PlaybackRate) -> f64 {
    match rate {
        PlaybackRate::Half => 0.5,
        PlaybackRate::Normal => 1.0,
        PlaybackRate::OneAndHalf => 1.5,
        PlaybackRate::Double => 2.0,
    }
}

struct ExtractionQueue {
    control: Arc<Control>,
    state: Mutex<ExtractionState>,
}

struct ExtractionState {
    active: Option<ExtractionId>,
    cancel: Option<Arc<AtomicBool>>,
    waiting: VecDeque<ExtractionJob>,
}

struct ExtractionJob {
    id: ExtractionId,
    path: PathBuf,
    request: ExtractionRequest,
}

impl ExtractionQueue {
    fn new(control: Arc<Control>) -> Self {
        Self {
            control,
            state: Mutex::new(ExtractionState {
                active: None,
                cancel: None,
                waiting: VecDeque::new(),
            }),
        }
    }

    fn submit(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        let mut state = lock(&self.state);
        if state.active == Some(id) || state.waiting.iter().any(|job| job.id == id) {
            return Err(PlaybackError::InvalidRequest);
        }
        if state.waiting.len() >= EXTRACTION_WAITING {
            return Err(PlaybackError::Busy);
        }
        state.waiting.push_back(ExtractionJob { id, path, request });
        Ok(())
    }

    fn next(&self) -> Option<(ExtractionJob, Arc<AtomicBool>)> {
        let mut state = lock(&self.state);
        let job = state.waiting.pop_front()?;
        let cancel = Arc::new(AtomicBool::new(false));
        state.active = Some(job.id);
        state.cancel = Some(cancel.clone());
        Some((job, cancel))
    }

    fn finish(&self, id: ExtractionId) -> bool {
        let mut state = lock(&self.state);
        if state.active != Some(id) {
            return false;
        }
        state.active = None;
        let cancel = state.cancel.take();
        cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire))
    }

    fn cancel(&self, id: ExtractionId) {
        let mut notify = false;
        {
            let mut state = lock(&self.state);
            if state.active == Some(id) {
                if let Some(cancel) = state.cancel.as_ref() {
                    cancel.store(true, Ordering::Release);
                }
            } else if let Some(index) = state.waiting.iter().position(|job| job.id == id) {
                notify = state.waiting.remove(index).is_some();
            }
        }
        if notify {
            self.control
                .emit(PlaybackEvent::Extracted(id, Err(PlaybackError::Cancelled)));
        }
    }
}

fn run_extraction_worker(queue: Arc<ExtractionQueue>, control: Arc<Control>, wake: Receiver<()>) {
    while wake.recv().is_ok() {
        while let Some((job, cancel)) = queue.next() {
            let result = execute_extraction(&job, cancel.as_ref());
            let cancelled = queue.finish(job.id);
            let result = match cancelled {
                true => Err(PlaybackError::Cancelled),
                false => result,
            };
            control.emit(PlaybackEvent::Extracted(job.id, result));
        }
    }
}

fn execute_extraction(
    job: &ExtractionJob,
    cancel: &impl CancellationCheck,
) -> Result<ExtractionResult, PlaybackError> {
    let stamp = source_stamp(&job.path)?;
    let result = match &job.request {
        ExtractionRequest::Metadata => discover(&job.path).map(ExtractionResult::Metadata),
        ExtractionRequest::Poster { max_size } => {
            let (pts, frame) = extract_poster(&job.path, *max_size, cancel)?;
            Ok(ExtractionResult::Poster(pts, frame))
        }
        ExtractionRequest::ScrubFrames { count, max_size } => {
            extract_scrub(&job.path, *count, *max_size, cancel).map(ExtractionResult::ScrubFrames)
        }
        ExtractionRequest::Waveform { bins } => {
            extract_waveform(&job.path, *bins, cancel).map(ExtractionResult::Waveform)
        }
    };
    match source_stamp(&job.path) {
        Ok(current) if current == stamp => result,
        Ok(_) => Err(PlaybackError::FileChanged),
        Err(error) => Err(error),
    }
}

fn extract_poster(
    path: &Path,
    max_size: PixelSize,
    cancel: &impl CancellationCheck,
) -> Result<(Duration, BgraFrame), PlaybackError> {
    let metadata = discover(path)?;
    let source = metadata.video.as_ref().and_then(|video| video.size);
    let duration = metadata.duration.unwrap_or_default();
    let session = DecodeSession::open(
        path,
        DecodeKind::Video,
        frame_caps(output_caps(source, Some(max_size)))?,
    )?;
    let first_target = if duration.is_zero() {
        Duration::ZERO
    } else {
        Duration::from_secs(1).min(duration / 10)
    };
    let first = frame_at(&session, first_target, cancel)?;
    if !is_black(&first) {
        return convert_frame(first);
    }
    if !duration.is_zero() {
        let later = Duration::from_secs(1).max(duration / 10);
        let last = duration.saturating_sub(Duration::from_millis(1));
        let second_target = later.min(last);
        if second_target > first_target {
            let second = frame_at(&session, second_target, cancel)?;
            if !is_black(&second) {
                return convert_frame(second);
            }
        }
    }
    let fallback = frame_at(&session, Duration::ZERO, cancel)?;
    convert_frame(fallback)
}

fn extract_scrub(
    path: &Path,
    count: u16,
    max_size: PixelSize,
    cancel: &impl CancellationCheck,
) -> Result<Vec<(Duration, BgraFrame)>, PlaybackError> {
    let metadata = discover(path)?;
    let source = metadata.video.as_ref().and_then(|video| video.size);
    let Some(duration) = metadata.duration.filter(|duration| !duration.is_zero()) else {
        return Ok(Vec::new());
    };
    let session = DecodeSession::open(
        path,
        DecodeKind::Video,
        frame_caps(output_caps(source, Some(max_size)))?,
    )?;
    let count = count.max(1);
    let mut frames = Vec::new();
    for index in 0..count {
        let numerator = u64::from(index) * 2 + 1;
        let denominator = u64::from(count) * 2;
        let target = scale_time(duration, numerator, denominator);
        let frame = match frame_at(&session, target, cancel) {
            Ok(frame) => frame,
            Err(PlaybackError::Cancelled) => return Err(PlaybackError::Cancelled),
            Err(_) if !frames.is_empty() => break,
            Err(error) => return Err(error),
        };
        let duplicate = frames.last().is_some_and(|(last, _)| frame.pts <= *last);
        if duplicate {
            continue;
        }
        let (pts, frame) = convert_frame(frame)?;
        frames.push((pts, frame));
    }
    Ok(frames)
}

fn extract_waveform(
    path: &Path,
    bins: u16,
    cancel: &impl CancellationCheck,
) -> Result<Arc<[f32]>, PlaybackError> {
    let metadata = discover(path)?;
    let bins = usize::from(bins).max(1);
    let session = DecodeSession::open(path, DecodeKind::Audio, audio_caps())?;
    session.play()?;
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    let mut state: Option<Waveform> = None;
    loop {
        let Some(sample) = session.pull_sample(deadline, cancel)? else {
            break;
        };
        let Some(caps) = sample.caps() else {
            continue;
        };
        let Some((channels, rate)) = audio_dimensions(caps) else {
            continue;
        };
        if state.is_none() {
            let total = match metadata.duration {
                Some(duration) if rate > 0 && !duration.is_zero() => {
                    frames_in(duration, rate).max(1)
                }
                Some(_) | None => {
                    let counted = count_audio_frames(path, cancel)?;
                    counted.1.max(1)
                }
            };
            state = Some(Waveform::new(bins, channels, total));
        }
        if let Some(waveform) = state.as_mut() {
            waveform.process(&sample, channels)?;
        }
    }
    let Some(waveform) = state else {
        return Err(PlaybackError::CorruptMedia);
    };
    Ok(waveform.finish())
}

struct Waveform {
    bins: usize,
    channels: usize,
    total_frames: u64,
    seen: u64,
    minima: Vec<f32>,
    maxima: Vec<f32>,
}

impl Waveform {
    fn new(bins: usize, channels: usize, total_frames: u64) -> Self {
        Self {
            bins,
            channels,
            total_frames,
            seen: 0,
            minima: vec![0.0; bins],
            maxima: vec![0.0; bins],
        }
    }

    fn process(&mut self, sample: &gst::Sample, channels: usize) -> Result<(), PlaybackError> {
        if channels != self.channels {
            return Ok(());
        }
        let Some(buffer) = sample.buffer() else {
            return Ok(());
        };
        let frame_bytes = self.channels * 4;
        let Ok(map) = buffer.map_readable() else {
            return Err(PlaybackError::CorruptMedia);
        };
        let data: &[u8] = &map;
        for frame in data.chunks_exact(frame_bytes) {
            let bin = self
                .seen
                .saturating_mul(self.bins as u64)
                .checked_div(self.total_frames)
                .map_or(0, |index| {
                    usize::try_from(index)
                        .unwrap_or(usize::MAX)
                        .min(self.bins.saturating_sub(1))
                });
            for channel in 0..self.channels {
                let start = channel * 4;
                let Some(bytes) = frame.get(start..start + 4) else {
                    continue;
                };
                let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                if !value.is_finite() {
                    continue;
                }
                if let Some(minimum) = self.minima.get_mut(bin) {
                    *minimum = minimum.min(value);
                }
                if let Some(maximum) = self.maxima.get_mut(bin) {
                    *maximum = maximum.max(value);
                }
            }
            self.seen = self.seen.saturating_add(1);
        }
        Ok(())
    }

    fn finish(self) -> Arc<[f32]> {
        let mut values = Vec::with_capacity(self.bins * 2);
        for bin in 0..self.bins {
            values.push(self.minima.get(bin).copied().unwrap_or(0.0));
            values.push(self.maxima.get(bin).copied().unwrap_or(0.0));
        }
        Arc::from(values)
    }
}

fn count_audio_frames(
    path: &Path,
    cancel: &impl CancellationCheck,
) -> Result<(u32, u64, u32), PlaybackError> {
    let session = DecodeSession::open(path, DecodeKind::Audio, audio_caps())?;
    session.play()?;
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    let mut channels = 0u32;
    let mut rate = 0u32;
    let mut frames = 0u64;
    loop {
        let Some(sample) = session.pull_sample(deadline, cancel)? else {
            break;
        };
        let Some(caps) = sample.caps() else {
            continue;
        };
        let Some((sample_channels, sample_rate)) = audio_dimensions(caps) else {
            continue;
        };
        channels = u32::try_from(sample_channels).unwrap_or(1);
        rate = sample_rate;
        let Some(buffer) = sample.buffer() else {
            continue;
        };
        let frame_bytes = sample_channels * 4;
        frames = frames.saturating_add((buffer.size() / frame_bytes) as u64);
    }
    Ok((channels, frames, rate))
}

fn audio_dimensions(caps: &gst::CapsRef) -> Option<(usize, u32)> {
    let info = gst_audio::AudioInfo::from_caps(caps).ok()?;
    let channels = usize::try_from(info.channels()).ok()?;
    if channels == 0 || channels > MAX_AUDIO_CHANNELS {
        return None;
    }
    Some((channels, info.rate()))
}

fn frames_in(duration: Duration, rate: u32) -> u64 {
    (duration.as_secs_f64() * f64::from(rate)).round() as u64
}

fn scale_time(time: Duration, numerator: u64, denominator: u64) -> Duration {
    if denominator == 0 {
        return Duration::ZERO;
    }
    let nanos = time.as_nanos().saturating_mul(u128::from(numerator)) / u128::from(denominator);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

fn convert_frame(raw: RawFrame) -> Result<(Duration, BgraFrame), PlaybackError> {
    let pts = raw.pts;
    BgraFrame::new(raw.size, raw.bytes)
        .map(|frame| (pts, frame))
        .map_err(|_| PlaybackError::CorruptMedia)
}

fn frame_at(
    session: &DecodeSession,
    target: Duration,
    cancel: &impl CancellationCheck,
) -> Result<RawFrame, PlaybackError> {
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    session.seek(target, deadline, cancel)?;
    match session.preroll(deadline, cancel)? {
        Some(frame) => Ok(frame),
        None => Err(PlaybackError::CorruptMedia),
    }
}

fn is_black(frame: &RawFrame) -> bool {
    let total = (frame.size.0 as usize).saturating_mul(frame.size.1 as usize);
    if total == 0 {
        return true;
    }
    let step = (total / 8192).max(1);
    let mut samples = 0usize;
    let mut dark = 0usize;
    for index in (0..total).step_by(step) {
        let at = index.saturating_mul(4);
        let Some(pixel) = frame.bytes.get(at..at.saturating_add(4)) else {
            break;
        };
        let luma =
            (29 * u32::from(pixel[0]) + 150 * u32::from(pixel[1]) + 77 * u32::from(pixel[2])) >> 8;
        if luma <= 8 {
            dark += 1;
        }
        samples += 1;
    }
    samples > 0 && dark * 100 >= samples * 98
}

fn find_step_target(
    path: &Path,
    source_size: Option<PixelSize>,
    anchor: Duration,
    step: FrameStep,
    duration: Option<Duration>,
    cancel: &impl CancellationCheck,
) -> Result<Duration, PlaybackError> {
    let caps = frame_caps(output_caps(source_size, Some(PixelSize(64, 64))))?;
    let session = DecodeSession::open(path, DecodeKind::Video, caps)?;
    let start = match step {
        FrameStep::Next => anchor,
        FrameStep::Previous => anchor.saturating_sub(STEP_SEARCH_WINDOW),
    };
    session.seek(start, Instant::now() + SEEK_TIMEOUT, cancel)?;
    session.play()?;
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    let mut previous = None;
    while let Some(frame) = session.sample(deadline, cancel)? {
        match step {
            FrameStep::Next => {
                if frame.pts > anchor {
                    return Ok(frame.pts);
                }
            }
            FrameStep::Previous => {
                if frame.pts < anchor {
                    previous = Some(frame.pts);
                } else if let Some(previous) = previous {
                    return Ok(previous);
                } else {
                    return Ok(anchor.saturating_sub(DEFAULT_FRAME_PERIOD));
                }
            }
        }
    }
    let fallback = match step {
        FrameStep::Next => duration
            .filter(|duration| *duration > anchor)
            .unwrap_or(anchor),
        FrameStep::Previous => {
            previous.unwrap_or_else(|| anchor.saturating_sub(DEFAULT_FRAME_PERIOD))
        }
    };
    Ok(fallback)
}

struct DecodeSession {
    path: PathBuf,
    pipeline: gst::Element,
    appsink: AppSink,
    bus: gst::Bus,
}

impl DecodeSession {
    fn open(path: &Path, kind: DecodeKind, caps: gst::Caps) -> Result<Self, PlaybackError> {
        let uri = file_uri(path)?;
        let pipeline = gst::ElementFactory::make("playbin")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        pipeline.set_property("uri", uri.as_str());
        pipeline.set_property_from_str(
            "flags",
            match kind {
                DecodeKind::Video => "video",
                DecodeKind::Audio => "audio",
            },
        );
        let appsink = AppSink::builder()
            .max_buffers(8)
            .drop(false)
            .sync(false)
            .enable_last_sample(false)
            .build();
        let (bin, _) = build_sink_bin(kind, &appsink, caps)?;
        match kind {
            DecodeKind::Video => pipeline.set_property("video-sink", &bin),
            DecodeKind::Audio => pipeline.set_property("audio-sink", &bin),
        }
        let bus = pipeline.bus().ok_or(PlaybackError::BackendUnavailable)?;
        pipeline
            .set_state(gst::State::Paused)
            .map_err(|_| PlaybackError::Interrupted)?;
        let session = Self {
            path: path.to_path_buf(),
            pipeline,
            appsink,
            bus,
        };
        let (result, state, _) = session.pipeline.state(Some(clock(STATE_TIMEOUT)));
        if result.is_err() || state != gst::State::Paused {
            return Err(read_bus_error(
                &session.bus,
                None,
                &session.path,
                PlaybackError::TimedOut,
            ));
        }
        while session.bus.pop().is_some() {}
        Ok(session)
    }

    fn play(&self) -> Result<(), PlaybackError> {
        self.pipeline
            .set_state(gst::State::Playing)
            .map_err(|_| PlaybackError::Interrupted)?;
        Ok(())
    }

    fn seek(
        &self,
        target: Duration,
        deadline: Instant,
        cancel: &impl CancellationCheck,
    ) -> Result<(), PlaybackError> {
        while self
            .appsink
            .try_pull_preroll(gst::ClockTime::ZERO)
            .is_some()
        {}
        let event = gst::event::Seek::builder(
            1.0,
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            clock(target),
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )
        .seqnum(gst::Seqnum::next())
        .build();
        if !self.pipeline.send_event(event) {
            return Err(PlaybackError::Interrupted);
        }
        loop {
            if cancel.is_cancelled() {
                return Err(PlaybackError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(PlaybackError::TimedOut);
            }
            let timeout = clock(remaining.min(CONVERSION_WAIT));
            match self.bus.timed_pop_filtered(
                timeout,
                &[
                    gst::MessageType::Error,
                    gst::MessageType::Eos,
                    gst::MessageType::AsyncDone,
                ],
            ) {
                None => {}
                Some(message) => match message.view() {
                    gst::MessageView::Error(error) => {
                        return Err(classify_error(
                            &error.error(),
                            error.src(),
                            None,
                            &self.path,
                        ));
                    }
                    gst::MessageView::Eos(..) | gst::MessageView::AsyncDone(..) => return Ok(()),
                    _ => {}
                },
            }
        }
    }

    fn preroll(
        &self,
        deadline: Instant,
        cancel: &impl CancellationCheck,
    ) -> Result<Option<RawFrame>, PlaybackError> {
        loop {
            if cancel.is_cancelled() {
                return Err(PlaybackError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(PlaybackError::TimedOut);
            }
            let timeout = clock(remaining.min(CONVERSION_WAIT));
            if let Some(sample) = self.appsink.try_pull_preroll(timeout) {
                let frame = raw_frame(&sample).ok_or(PlaybackError::CorruptMedia)?;
                return Ok(Some(frame));
            }
            if self.appsink.is_eos() {
                return Ok(None);
            }
            if let Some(error) = self.poll_error() {
                return Err(error);
            }
        }
    }

    fn sample(
        &self,
        deadline: Instant,
        cancel: &impl CancellationCheck,
    ) -> Result<Option<RawFrame>, PlaybackError> {
        match self.pull_sample(deadline, cancel)? {
            Some(sample) => {
                let frame = raw_frame(&sample).ok_or(PlaybackError::CorruptMedia)?;
                Ok(Some(frame))
            }
            None => Ok(None),
        }
    }

    fn pull_sample(
        &self,
        deadline: Instant,
        cancel: &impl CancellationCheck,
    ) -> Result<Option<gst::Sample>, PlaybackError> {
        loop {
            if cancel.is_cancelled() {
                return Err(PlaybackError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(PlaybackError::TimedOut);
            }
            let timeout = clock(remaining.min(CONVERSION_WAIT));
            if let Some(sample) = self.appsink.try_pull_sample(timeout) {
                return Ok(Some(sample));
            }
            if self.appsink.is_eos() {
                return Ok(None);
            }
            if let Some(error) = self.poll_error() {
                return Err(error);
            }
        }
    }

    fn poll_error(&self) -> Option<PlaybackError> {
        let mut classified = None;
        while let Some(message) = self.bus.pop() {
            if let Some(error) = classify_bus_message(&message, None, &self.path) {
                classified = Some(error);
            }
        }
        classified
    }
}

impl Drop for DecodeSession {
    fn drop(&mut self) {
        stop_pipeline(&self.pipeline, "media.extraction.teardown");
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::thread;
    use std::time::{Duration, Instant};

    use gstreamer as gst;
    use gstreamer_app::{AppSinkCallbacks, AppSrc};

    use super::*;

    const WAIT: Duration = Duration::from_secs(15);

    struct Recorder {
        events: Arc<Mutex<Vec<PlaybackEvent>>>,
    }

    impl Recorder {
        fn new() -> (Self, PlaybackEventSink) {
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = events.clone();
            let sink: PlaybackEventSink = Arc::new(move |event| {
                lock(&captured).push(event);
            });
            (Self { events }, sink)
        }

        fn wait_until(
            &self,
            timeout: Duration,
            predicate: impl Fn(&[PlaybackEvent]) -> bool,
        ) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                {
                    let events = lock(&self.events);
                    if predicate(&events) {
                        return true;
                    }
                }
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn drain(&self) -> Vec<PlaybackEvent> {
            let mut events = lock(&self.events);
            std::mem::take(&mut *events)
        }
    }

    #[derive(Default)]
    struct Observed {
        frames: Vec<FrameRecord>,
        states: Vec<PlaybackSnapshot>,
        seeked: Vec<(u64, Duration)>,
        extracted: Vec<(ExtractionId, Result<ExtractionResult, PlaybackError>)>,
    }

    struct FrameRecord {
        pts: Duration,
        size: PixelSize,
        bytes: Vec<u8>,
    }

    fn observe(events: Vec<PlaybackEvent>) -> Observed {
        let mut observed = Observed::default();
        for event in events {
            match event {
                PlaybackEvent::Frame { pts, pixels, .. } => match pixels {
                    VideoPixels::Bgra(frame) => {
                        let (size, bytes) = frame.into_parts();
                        observed.frames.push(FrameRecord { pts, size, bytes });
                    }
                },
                PlaybackEvent::State(_, snapshot) => observed.states.push(snapshot),
                PlaybackEvent::Seeked {
                    revision, position, ..
                } => observed.seeked.push((revision, position)),
                PlaybackEvent::Extracted(id, result) => observed.extracted.push((id, result)),
                PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(..) => {}
            }
        }
        observed
    }

    fn frame_count(events: &[PlaybackEvent]) -> usize {
        events
            .iter()
            .filter(|event| matches!(event, PlaybackEvent::Frame { .. }))
            .count()
    }

    fn error_free(observed: &Observed) -> bool {
        observed
            .states
            .iter()
            .all(|snapshot| snapshot.status != PlaybackStatus::Error)
    }

    fn ready_snapshot(recorder: &Recorder) -> PlaybackSnapshot {
        observe(recorder.drain())
            .states
            .into_iter()
            .find(|snapshot| snapshot.status == PlaybackStatus::Ready)
            .unwrap_or_default()
    }

    fn open_ready(
        recorder: &Recorder,
        playback: &dyn PlaybackBackend,
        session: SessionId,
        path: &Path,
        size: PixelSize,
    ) -> PlaybackSnapshot {
        playback
            .open(
                session,
                OpenRequest {
                    path: path.to_path_buf(),
                    video_size: Some(size),
                    ..OpenRequest::default()
                },
            )
            .unwrap_or_else(|error| panic!("open failed: {error:?}"));
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(|event| {
                    matches!(event, PlaybackEvent::State(_, snapshot) if snapshot.status == PlaybackStatus::Ready || snapshot.status == PlaybackStatus::Error)
                })
            }),
            "open timed out"
        );
        let snapshot = ready_snapshot(recorder);
        assert_eq!(snapshot.status, PlaybackStatus::Ready);
        snapshot
    }

    fn play(playback: &dyn PlaybackBackend, session: SessionId) {
        playback
            .play(session)
            .unwrap_or_else(|error| panic!("play failed: {error:?}"));
    }

    fn close_and_wait(recorder: &Recorder, playback: &dyn PlaybackBackend, session: SessionId) {
        playback.close(session);
        assert!(
            recorder.wait_until(WAIT, |events| {
                events
                    .iter()
                    .any(|event| matches!(event, PlaybackEvent::Closed(id) if *id == session))
            }),
            "close timed out"
        );
        recorder.drain();
    }

    fn wait_frames(recorder: &Recorder, count: usize) {
        assert!(
            recorder.wait_until(WAIT, |events| frame_count(events) >= count),
            "expected {count} frames"
        );
    }

    fn wait_seeked(recorder: &Recorder, revision: u64) {
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(|event| {
                    matches!(event, PlaybackEvent::Seeked { revision: found, .. } if *found == revision)
                })
            }),
            "seek {revision} timed out"
        );
    }

    fn ensure_frame_at(recorder: &Recorder, observed: &Observed, pts: Duration) {
        if observed.frames.iter().any(|frame| frame.pts == pts) {
            return;
        }
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Frame { pts: found, .. } if *found == pts),
                )
            }),
            "frame at {pts:?} timed out"
        );
        recorder.drain();
    }

    fn luma_average(frame: &FrameRecord, first_row: usize, last_row: usize) -> f64 {
        let width = frame.size.0 as usize;
        let rows = frame.size.1 as usize;
        let mut total = 0.0;
        let mut samples = 0usize;
        for row in first_row..last_row.min(rows) {
            for column in 0..width {
                let at = (row * width + column) * 4;
                if let Some(pixel) = frame.bytes.get(at..at + 4) {
                    total += f64::from(
                        (29 * u32::from(pixel[0])
                            + 150 * u32::from(pixel[1])
                            + 77 * u32::from(pixel[2]))
                            >> 8,
                    );
                    samples += 1;
                }
            }
        }
        if samples == 0 {
            0.0
        } else {
            total / samples as f64
        }
    }

    fn fixture_path(label: &str, name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "openflow-media-{}-{label}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap_or_else(|error| panic!("fixture dir: {error}"));
        directory.join(format!("{name}.webm"))
    }

    fn run_pipeline(description: &str) {
        let element =
            gst::parse::launch(description).unwrap_or_else(|error| panic!("fixture: {error}"));
        let bus = element.bus().unwrap_or_else(|| panic!("fixture bus"));
        if element.set_state(gst::State::Playing).is_err() {
            panic!("fixture refuses to play");
        }
        let message = bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(30),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        if element.set_state(gst::State::Null).is_err() {
            panic!("fixture refuses to stop");
        }
        match message {
            Some(message) => match message.view() {
                gst::MessageView::Eos(..) => {}
                gst::MessageView::Error(error) => panic!("fixture error: {:?}", error.error()),
                _ => panic!("fixture ended without EOS"),
            },
            None => panic!("fixture timed out"),
        }
    }

    fn av_fixture(label: &str) -> PathBuf {
        let path = fixture_path(label, "av");
        let location = path.display().to_string();
        run_pipeline(&format!(
            "webmmux name=mux ! filesink location=\"{location}\" videotestsrc num-buffers=90 pattern=smpte ! video/x-raw,width=160,height=90,framerate=30/1 ! vp8enc deadline=1 ! mux. audiotestsrc num-buffers=30 samplesperbuffer=4800 wave=sine freq=440 volume=0.5 ! audio/x-raw,rate=48000,channels=2 ! opusenc ! mux."
        ));
        path
    }

    fn video_only_fixture(label: &str) -> PathBuf {
        let path = fixture_path(label, "video");
        let location = path.display().to_string();
        run_pipeline(&format!(
            "videotestsrc num-buffers=30 pattern=smpte ! video/x-raw,width=160,height=90,framerate=30/1 ! vp8enc deadline=1 ! webmmux ! filesink location=\"{location}\""
        ));
        path
    }

    fn red_fixture(label: &str) -> PathBuf {
        let path = fixture_path(label, "red");
        let location = path.display().to_string();
        run_pipeline(&format!(
            "videotestsrc num-buffers=10 pattern=solid-color foreground-color=0xffff0000 ! video/x-raw,width=64,height=64,framerate=30/1 ! vp8enc deadline=1 ! webmmux ! filesink location=\"{location}\""
        ));
        path
    }

    fn vfr_fixture(label: &str) -> PathBuf {
        let path = fixture_path(label, "vfr");
        let location = path.display().to_string();
        let element = gst::parse::launch(&format!(
            "appsrc name=src format=time is-live=false ! video/x-raw,format=BGRA,width=32,height=32,framerate=30/1 ! videoconvert ! vp8enc deadline=1000000 ! webmmux ! filesink location=\"{location}\""
        ))
        .unwrap_or_else(|error| panic!("vfr fixture: {error}"));
        let bin = element
            .downcast_ref::<gst::Bin>()
            .unwrap_or_else(|| panic!("vfr fixture bin"));
        let source = bin
            .by_name("src")
            .and_then(|element| element.downcast::<AppSrc>().ok())
            .unwrap_or_else(|| panic!("vfr appsrc"));
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", 32i32)
            .field("height", 32i32)
            .field("framerate", gst::Fraction::new(30, 1))
            .build();
        source.set_caps(Some(&caps));
        let bus = element.bus().unwrap_or_else(|| panic!("vfr bus"));
        if element.set_state(gst::State::Playing).is_err() {
            panic!("vfr fixture refuses to play");
        }
        for pts in [0u64, 100, 150, 400, 450, 900] {
            let mut buffer = gst::Buffer::from_slice(vec![0u8; 32 * 32 * 4]);
            if let Some(buffer) = buffer.get_mut() {
                buffer.set_pts(gst::ClockTime::from_mseconds(pts));
                buffer.set_duration(gst::ClockTime::from_mseconds(30));
            }
            assert!(source.push_buffer(buffer).is_ok());
        }
        assert!(source.end_of_stream().is_ok());
        let message = bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(30),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        if element.set_state(gst::State::Null).is_err() {
            panic!("vfr fixture refuses to stop");
        }
        match message {
            Some(message) => match message.view() {
                gst::MessageView::Eos(..) => {}
                gst::MessageView::Error(error) => panic!("vfr fixture error: {:?}", error.error()),
                _ => panic!("vfr fixture ended without EOS"),
            },
            None => panic!("vfr fixture timed out"),
        }
        path
    }

    fn start_backend() -> (Recorder, Arc<dyn PlaybackBackend>) {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let (recorder, sink) = Recorder::new();
        let playback = backend(sink).unwrap_or_else(|error| panic!("backend: {error:?}"));
        (recorder, playback)
    }

    #[test]
    fn gstreamer_delivers_scaled_bgra_on_pipeline_clock() {
        let (recorder, playback) = start_backend();
        let av = av_fixture("delivers");
        let session = SessionId(1);
        let ready = open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &av,
            PixelSize(80, 45),
        );
        let metadata = ready.metadata.clone().unwrap_or_default();
        assert_eq!(
            metadata.video.as_ref().and_then(|video| video.size),
            Some(PixelSize(160, 90))
        );
        assert_eq!(
            metadata.audio.as_ref().and_then(|audio| audio.sample_rate),
            Some(48_000)
        );
        assert_eq!(
            metadata.audio.as_ref().and_then(|audio| audio.channels),
            Some(2)
        );
        let duration = metadata.duration.unwrap_or_default();
        assert!(
            duration >= Duration::from_millis(2_700),
            "duration {duration:?}"
        );

        play(playback.as_ref(), session);
        wait_frames(&recorder, 6);
        let observed = observe(recorder.drain());
        assert!(observed.frames.len() >= 6);
        let mut previous = None;
        for frame in &observed.frames {
            assert_eq!(frame.size, PixelSize(80, 45));
            assert_eq!(frame.bytes.len(), 80 * 45 * 4);
            assert!(
                frame
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 255)
            );
            if let Some(previous) = previous {
                assert!(frame.pts > previous, "non-monotonic frame times");
            }
            previous = Some(frame.pts);
        }
        let first = observed.frames.first().unwrap_or_else(|| panic!("frame"));
        assert!(first.pts <= Duration::from_millis(120));
        let top = luma_average(first, 0, 9);
        let bottom = luma_average(first, 36, 45);
        assert!(top > bottom + 15.0, "row order top {top} bottom {bottom}");
        close_and_wait(&recorder, playback.as_ref(), session);

        let session = SessionId(2);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &av,
            PixelSize(640, 360),
        );
        play(playback.as_ref(), session);
        wait_frames(&recorder, 2);
        let observed = observe(recorder.drain());
        assert!(
            observed
                .frames
                .iter()
                .all(|frame| frame.size == PixelSize(160, 90))
        );
        close_and_wait(&recorder, playback.as_ref(), session);

        let red = red_fixture("delivers");
        let session = SessionId(3);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &red,
            PixelSize(64, 64),
        );
        play(playback.as_ref(), session);
        wait_frames(&recorder, 1);
        let observed = observe(recorder.drain());
        let frame = observed
            .frames
            .first()
            .unwrap_or_else(|| panic!("red frame"));
        let center = (32 * 64 + 32) * 4;
        let pixel = &frame.bytes[center..center + 4];
        assert!(pixel[2] > 170, "red channel {}", pixel[2]);
        assert!(pixel[0] < 80, "blue channel {}", pixel[0]);
        assert!(pixel[1] < 80, "green channel {}", pixel[1]);
        assert_eq!(pixel[3], 255);
        close_and_wait(&recorder, playback.as_ref(), session);

        let video_only = video_only_fixture("delivers");
        let session = SessionId(4);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &video_only,
            PixelSize(80, 45),
        );
        play(playback.as_ref(), session);
        wait_frames(&recorder, 3);
        close_and_wait(&recorder, playback.as_ref(), session);

        let sink = video_appsink(AppSinkCallbacks::builder().build());
        assert_eq!(sink.max_buffers(), 1);
        assert!(sink.is_sync());
        assert!(!sink.enables_last_sample());
        assert!(sink.property::<bool>("drop"));
    }

    #[test]
    fn gstreamer_extracts_poster_scrub_and_pcm() {
        let (recorder, playback) = start_backend();
        let av = av_fixture("extracts");
        let session = SessionId(1);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &av,
            PixelSize(80, 45),
        );
        play(playback.as_ref(), session);
        wait_frames(&recorder, 3);
        recorder.drain();

        let metadata_id = ExtractionId(1);
        playback
            .extract(metadata_id, av.clone(), ExtractionRequest::Metadata)
            .unwrap_or_else(|error| panic!("extract metadata: {error:?}"));
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Extracted(id, _) if *id == metadata_id),
                )
            }),
            "metadata timed out"
        );
        wait_frames(&recorder, 1);
        let observed = observe(recorder.drain());
        assert!(
            !observed.frames.is_empty(),
            "playback stopped during metadata"
        );
        assert!(error_free(&observed));
        let metadata = observed
            .extracted
            .into_iter()
            .find_map(|(id, result)| match (id, result) {
                (id, Ok(ExtractionResult::Metadata(metadata))) if id == metadata_id => {
                    Some(metadata)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("metadata result"));
        assert_eq!(
            metadata.video.as_ref().and_then(|video| video.size),
            Some(PixelSize(160, 90))
        );

        let poster_id = ExtractionId(2);
        playback
            .extract(
                poster_id,
                av.clone(),
                ExtractionRequest::Poster {
                    max_size: PixelSize(64, 64),
                },
            )
            .unwrap_or_else(|error| panic!("extract poster: {error:?}"));
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Extracted(id, _) if *id == poster_id),
                )
            }),
            "poster timed out"
        );
        let observed = observe(recorder.drain());
        assert!(
            error_free(&observed),
            "playback failed during poster extraction"
        );
        let (poster_pts, poster) = observed
            .extracted
            .into_iter()
            .find_map(|(id, result)| match (id, result) {
                (id, Ok(ExtractionResult::Poster(pts, frame))) if id == poster_id => {
                    Some((pts, frame))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("poster result"));
        let (poster_size, poster_bytes) = poster.into_parts();
        assert_eq!(poster_size, PixelSize(64, 36));
        assert_eq!(poster_bytes.len(), 64 * 36 * 4);
        assert!(
            poster_pts >= Duration::from_millis(180),
            "poster {poster_pts:?}"
        );
        assert!(
            poster_pts <= Duration::from_millis(420),
            "poster {poster_pts:?}"
        );
        assert!(
            luma_average(
                &FrameRecord {
                    pts: poster_pts,
                    size: poster_size,
                    bytes: poster_bytes,
                },
                0,
                4
            ) > 30.0,
            "poster is black"
        );

        let scrub_id = ExtractionId(3);
        playback
            .extract(
                scrub_id,
                av.clone(),
                ExtractionRequest::ScrubFrames {
                    count: 10,
                    max_size: PixelSize(48, 48),
                },
            )
            .unwrap_or_else(|error| panic!("extract scrub: {error:?}"));
        assert!(
            recorder.wait_until(Duration::from_secs(30), |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Extracted(id, _) if *id == scrub_id),
                )
            }),
            "scrub timed out"
        );
        let observed = observe(recorder.drain());
        assert!(
            error_free(&observed),
            "playback failed during scrub extraction"
        );
        let scrub = observed
            .extracted
            .into_iter()
            .find_map(|(id, result)| match (id, result) {
                (id, Ok(ExtractionResult::ScrubFrames(frames))) if id == scrub_id => Some(frames),
                _ => None,
            })
            .unwrap_or_else(|| panic!("scrub result"));
        assert_eq!(scrub.len(), 10);
        let first = scrub.first().unwrap_or_else(|| panic!("scrub")).0;
        let last = scrub.last().unwrap_or_else(|| panic!("scrub")).0;
        assert!(first >= Duration::from_millis(100));
        assert!(last >= Duration::from_millis(2_600));
        let mut previous = None;
        for (pts, frame) in scrub {
            if let Some(previous) = previous {
                assert!(pts > previous, "scrub frames are not ordered");
            }
            previous = Some(pts);
            let (size, bytes) = frame.into_parts();
            assert!(size.0 <= 48 && size.1 <= 48);
            assert_eq!(bytes.len(), size.0 as usize * size.1 as usize * 4);
        }

        let waveform_id = ExtractionId(4);
        playback
            .extract(
                waveform_id,
                av.clone(),
                ExtractionRequest::Waveform { bins: 64 },
            )
            .unwrap_or_else(|error| panic!("extract waveform: {error:?}"));
        assert!(
            recorder.wait_until(Duration::from_secs(30), |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Extracted(id, _) if *id == waveform_id),
                )
            }),
            "waveform timed out"
        );
        let observed = observe(recorder.drain());
        assert!(error_free(&observed));
        let waveform = observed
            .extracted
            .into_iter()
            .find_map(|(id, result)| match (id, result) {
                (id, Ok(ExtractionResult::Waveform(values))) if id == waveform_id => Some(values),
                _ => None,
            })
            .unwrap_or_else(|| panic!("waveform result"));
        assert_eq!(waveform.len(), 64 * 2);
        let mut loud = 0;
        for pair in waveform.as_chunks::<2>().0 {
            assert!(pair[0] <= pair[1]);
            if pair[1] > 0.2 && pair[0] < -0.2 {
                loud += 1;
            }
        }
        assert!(loud >= 40, "only {loud} loud bins");

        let cancel_id = ExtractionId(5);
        playback
            .extract(
                cancel_id,
                av.clone(),
                ExtractionRequest::Waveform { bins: 2048 },
            )
            .unwrap_or_else(|error| panic!("extract cancel: {error:?}"));
        playback.cancel_extraction(cancel_id);
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(|event| {
                    matches!(event, PlaybackEvent::Extracted(id, Err(PlaybackError::Cancelled)) if *id == cancel_id)
                })
            }),
            "cancellation timed out"
        );
        let release_id = ExtractionId(6);
        playback
            .extract(release_id, av, ExtractionRequest::Metadata)
            .unwrap_or_else(|error| panic!("extract release: {error:?}"));
        assert!(
            recorder.wait_until(WAIT, |events| {
                events.iter().any(
                    |event| matches!(event, PlaybackEvent::Extracted(id, _) if *id == release_id),
                )
            }),
            "extraction did not resume after cancellation"
        );
        close_and_wait(&recorder, playback.as_ref(), session);
    }

    #[test]
    fn gstreamer_distinguishes_missing_codec_and_output() {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let pipeline = gst::Pipeline::new();
        let bus = pipeline.bus().unwrap_or_else(|| panic!("bus"));
        let path = Path::new("/nonexistent/openflow-media-fixture.webm");

        let caps = gst::Caps::builder("video/x-unknown").build();
        let missing = gstreamer_pbutils::MissingPluginMessage::builder_for_decoder(&caps)
            .src(&pipeline)
            .build();
        assert!(bus.post(missing).is_ok());
        let message = bus
            .pop()
            .unwrap_or_else(|| panic!("missing plugin message"));
        assert_eq!(
            classify_bus_message(&message, None, path),
            Some(PlaybackError::UnsupportedCodec)
        );

        let audio = gst::ElementFactory::make("fakesink")
            .build()
            .unwrap_or_else(|error| panic!("fakesink: {error}"));
        let output = gst::message::Error::builder(
            gst::ResourceError::OpenWrite,
            "Failed to open audio device for playback",
        )
        .src(&audio)
        .build();
        assert!(bus.post(output).is_ok());
        let message = bus.pop().unwrap_or_else(|| panic!("output message"));
        assert_eq!(
            classify_bus_message(&message, Some(&audio), path),
            Some(PlaybackError::OutputUnavailable)
        );

        let codec =
            gst::message::Error::builder(gst::StreamError::CodecNotFound, "no codec").build();
        assert!(bus.post(codec).is_ok());
        let message = bus.pop().unwrap_or_else(|| panic!("codec message"));
        assert_eq!(
            classify_bus_message(&message, None, path),
            Some(PlaybackError::UnsupportedCodec)
        );

        let missing_file =
            gst::message::Error::builder(gst::ResourceError::OpenRead, "Could not open file")
                .build();
        assert!(bus.post(missing_file).is_ok());
        let message = bus.pop().unwrap_or_else(|| panic!("file message"));
        assert_eq!(
            classify_bus_message(&message, None, path),
            Some(PlaybackError::FileMissing)
        );

        let denied =
            gst::message::Error::builder(gst::ResourceError::NotAuthorized, "Permission denied")
                .build();
        assert!(bus.post(denied).is_ok());
        let message = bus.pop().unwrap_or_else(|| panic!("permission message"));
        assert_eq!(
            classify_bus_message(&message, None, path),
            Some(PlaybackError::PermissionDenied)
        );

        let missing_audio =
            gstreamer_pbutils::MissingPluginMessage::builder_for_element("autoaudiosink")
                .src(&audio)
                .build();
        assert!(bus.post(missing_audio).is_ok());
        let message = bus.pop().unwrap_or_else(|| panic!("audio plugin message"));
        assert_eq!(
            classify_bus_message(&message, None, path),
            Some(PlaybackError::OutputUnavailable)
        );
    }

    #[test]
    fn gstreamer_seek_discards_old_segment_and_closes() {
        let (recorder, playback) = start_backend();
        let av = av_fixture("seek");
        let session = SessionId(1);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &av,
            PixelSize(80, 45),
        );
        play(playback.as_ref(), session);
        wait_frames(&recorder, 4);
        recorder.drain();

        playback
            .seek(session, 1, Duration::from_millis(1_200), SeekMode::Accurate)
            .unwrap_or_else(|error| panic!("seek: {error:?}"));
        wait_seeked(&recorder, 1);
        let observed = observe(recorder.drain());
        let position = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 1)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("seek ack"));
        assert!(
            position >= Duration::from_millis(1_100),
            "seek ack {position:?}"
        );
        assert!(
            position <= Duration::from_millis(1_400),
            "seek ack {position:?}"
        );
        assert!(
            observed
                .frames
                .iter()
                .all(|frame| frame.pts >= Duration::from_millis(1_100))
        );
        wait_frames(&recorder, 2);
        let observed = observe(recorder.drain());
        assert!(
            observed
                .frames
                .iter()
                .all(|frame| frame.pts >= Duration::from_millis(1_100))
        );

        playback
            .seek(session, 2, Duration::from_millis(500), SeekMode::Keyframe)
            .unwrap_or_else(|error| panic!("seek: {error:?}"));
        wait_seeked(&recorder, 2);
        let observed = observe(recorder.drain());
        let position = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 2)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("keyframe ack"));
        assert!(position <= Duration::from_millis(500));
        wait_frames(&recorder, 1);
        let observed = observe(recorder.drain());
        assert!(
            observed
                .frames
                .iter()
                .all(|frame| frame.pts <= Duration::from_millis(500))
        );

        playback
            .pause(session)
            .unwrap_or_else(|error| panic!("pause: {error:?}"));
        thread::sleep(Duration::from_millis(200));
        recorder.drain();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(frame_count(&recorder.drain()), 0);

        playback
            .step(session, 3, FrameStep::Next)
            .unwrap_or_else(|error| panic!("step: {error:?}"));
        wait_seeked(&recorder, 3);
        let observed = observe(recorder.drain());
        let first = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 3)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("step ack"));
        ensure_frame_at(&recorder, &observed, first);

        playback
            .step(session, 4, FrameStep::Next)
            .unwrap_or_else(|error| panic!("step: {error:?}"));
        wait_seeked(&recorder, 4);
        let observed = observe(recorder.drain());
        let second = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 4)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("second step ack"));
        assert!(second > first);
        ensure_frame_at(&recorder, &observed, second);

        playback
            .step(session, 5, FrameStep::Previous)
            .unwrap_or_else(|error| panic!("step: {error:?}"));
        wait_seeked(&recorder, 5);
        let observed = observe(recorder.drain());
        let third = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 5)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("third step ack"));
        assert!(third < second);
        ensure_frame_at(&recorder, &observed, third);

        close_and_wait(&recorder, playback.as_ref(), session);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(frame_count(&recorder.drain()), 0);

        for round in 0..2u64 {
            let session = SessionId(10 + round);
            open_ready(
                &recorder,
                playback.as_ref(),
                session,
                &av,
                PixelSize(80, 45),
            );
            play(playback.as_ref(), session);
            wait_frames(&recorder, 2);
            close_and_wait(&recorder, playback.as_ref(), session);
            thread::sleep(Duration::from_millis(150));
            assert_eq!(frame_count(&recorder.drain()), 0);
        }

        let loading = SessionId(20);
        playback
            .open(
                loading,
                OpenRequest {
                    path: av.clone(),
                    video_size: Some(PixelSize(80, 45)),
                    ..OpenRequest::default()
                },
            )
            .unwrap_or_else(|error| panic!("open: {error:?}"));
        playback.close(loading);
        assert!(
            recorder.wait_until(Duration::from_secs(20), |events| {
                events
                    .iter()
                    .any(|event| matches!(event, PlaybackEvent::Closed(id) if *id == loading))
            }),
            "close during load timed out"
        );
        recorder.drain();

        let vfr = vfr_fixture("seek");
        let session = SessionId(30);
        open_ready(
            &recorder,
            playback.as_ref(),
            session,
            &vfr,
            PixelSize(96, 96),
        );
        playback
            .seek(session, 1, Duration::ZERO, SeekMode::Accurate)
            .unwrap_or_else(|error| panic!("seek: {error:?}"));
        wait_seeked(&recorder, 1);
        let observed = observe(recorder.drain());
        let start = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 1)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("vfr seek ack"));
        assert_eq!(start, Duration::ZERO);
        ensure_frame_at(&recorder, &observed, Duration::ZERO);

        for (revision, expected) in [(2u64, 100u64), (3, 150), (4, 400)] {
            playback
                .step(session, revision, FrameStep::Next)
                .unwrap_or_else(|error| panic!("step: {error:?}"));
            wait_seeked(&recorder, revision);
            let observed = observe(recorder.drain());
            let position = observed
                .seeked
                .iter()
                .find(|(found, _)| *found == revision)
                .map(|(_, position)| *position)
                .unwrap_or_else(|| panic!("vfr step ack"));
            assert_eq!(position, Duration::from_millis(expected), "step {revision}");
            ensure_frame_at(&recorder, &observed, position);
        }

        playback
            .step(session, 5, FrameStep::Previous)
            .unwrap_or_else(|error| panic!("step: {error:?}"));
        wait_seeked(&recorder, 5);
        let observed = observe(recorder.drain());
        let back = observed
            .seeked
            .iter()
            .find(|(revision, _)| *revision == 5)
            .map(|(_, position)| *position)
            .unwrap_or_else(|| panic!("vfr step back"));
        assert_eq!(back, Duration::from_millis(150));
        ensure_frame_at(&recorder, &observed, back);
        close_and_wait(&recorder, playback.as_ref(), session);
    }

    #[test]
    fn gstreamer_sink_bins_negotiate_base_elements_and_clock() {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let sink = video_appsink(AppSinkCallbacks::builder().build());
        assert_eq!(sink.max_buffers(), 1);
        assert!(sink.is_sync());
        assert!(!sink.enables_last_sample());
        assert!(sink.property::<bool>("drop"));

        let caps = frame_caps(OutputCaps::Fixed(PixelSize(160, 90)))
            .unwrap_or_else(|error| panic!("caps: {error:?}"));
        let (bin, filter) = build_sink_bin(DecodeKind::Video, &sink, caps.clone())
            .unwrap_or_else(|error| panic!("sink bin: {error:?}"));
        let names: Vec<String> = {
            let mut names = Vec::new();
            let mut elements = bin.iterate_recurse();
            while let Ok(Some(element)) = elements.next() {
                if let Some(factory) = element.factory() {
                    names.push(factory.name().to_string());
                }
            }
            names
        };
        for expected in ["videoconvert", "videoscale", "capsfilter"] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected} in {names:?}"
            );
        }
        assert_eq!(
            filter.property::<gst::Caps>("caps").to_string(),
            caps.to_string()
        );

        let audio = audio_sink_element().unwrap_or_else(|error| panic!("audio sink: {error:?}"));
        let expected =
            std::env::var(AUDIO_SINK_ENV).unwrap_or_else(|_| DEFAULT_AUDIO_SINK.to_owned());
        assert_eq!(
            audio.factory().map(|factory| factory.name().to_string()),
            Some(expected)
        );
        if audio.find_property("sync").is_some() {
            assert!(audio.property::<bool>("sync"));
        }
    }

    #[test]
    fn gstreamer_rejects_frames_above_the_storage_cap() {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", MAX_FRAME_EDGE as i32 + 1)
            .field("height", MAX_FRAME_EDGE as i32)
            .build();
        let row = (MAX_FRAME_EDGE as usize + 1) * 4;
        let mut buffer = gst::Buffer::with_size(row * MAX_FRAME_EDGE as usize)
            .unwrap_or_else(|error| panic!("buffer: {error:?}"));
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_pts(gst::ClockTime::from_mseconds(1));
        }
        let sample = gst::Sample::builder().caps(&caps).buffer(&buffer).build();
        assert!(raw_frame(&sample).is_none());
    }

    #[test]
    fn gstreamer_checks_installed_h264_aac_and_hevc_decoders() {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let codecs: &[(&str, &str, &[&str])] = &[
            (
                "H.264",
                "OPENFLOW_MEDIA_H264_FIXTURE",
                &["avdec_h264", "openh264dec", "vah264dec"],
            ),
            ("AAC", "OPENFLOW_MEDIA_AAC_FIXTURE", &["avdec_aac", "faad"]),
            (
                "HEVC",
                "OPENFLOW_MEDIA_HEVC_FIXTURE",
                &["avdec_hevc", "vah265dec"],
            ),
        ];
        for (label, variable, decoders) in codecs {
            let installed = decoders
                .iter()
                .find(|name| gst::ElementFactory::make(name).build().is_ok());
            let Some(_decoder) = installed else {
                eprintln!("{label}: no decoder among {decoders:?}; check skipped");
                continue;
            };
            let Some(path) = std::env::var_os(variable) else {
                eprintln!("{label}: set {variable} to a local fixture to check decoding");
                continue;
            };
            let (recorder, playback) = start_backend();
            let session = SessionId(1);
            let snapshot = open_ready(
                &recorder,
                playback.as_ref(),
                session,
                &PathBuf::from(path),
                PixelSize(320, 180),
            );
            let has_video = snapshot
                .metadata
                .as_ref()
                .is_some_and(|metadata| metadata.video.is_some());
            play(playback.as_ref(), session);
            if has_video {
                wait_frames(&recorder, 1);
            } else {
                thread::sleep(Duration::from_millis(200));
            }
            assert!(
                error_free(&observe(recorder.drain())),
                "{label} playback failed"
            );
            close_and_wait(&recorder, playback.as_ref(), session);
        }
    }

    #[test]
    fn source_stamp_detects_changes_and_removal() {
        let path =
            std::env::temp_dir().join(format!("openflow-media-stamp-{}", std::process::id()));
        std::fs::write(&path, b"one").unwrap_or_else(|error| panic!("write: {error}"));
        let first = source_stamp(&path).unwrap_or_else(|error| panic!("first: {error:?}"));
        std::fs::write(&path, b"changed").unwrap_or_else(|error| panic!("rewrite: {error}"));
        let second = source_stamp(&path).unwrap_or_else(|error| panic!("second: {error:?}"));
        assert_ne!(first, second);
        std::fs::remove_file(&path).unwrap_or_else(|error| panic!("remove: {error}"));
        assert_eq!(source_stamp(&path), Err(PlaybackError::FileMissing));
    }

    #[test]
    fn fitted_size_respects_cap_and_preserves_aspect() {
        assert_eq!(
            fitted_size(PixelSize(160, 90), PixelSize(80, 45)),
            PixelSize(80, 45)
        );
        assert_eq!(
            fitted_size(PixelSize(160, 90), PixelSize(640, 360)),
            PixelSize(160, 90)
        );
        assert_eq!(
            fitted_size(PixelSize(4000, 2000), PixelSize(1920, 1080)),
            PixelSize(1920, 960)
        );
        assert_eq!(
            fitted_size(PixelSize(100, 200), PixelSize(50, 50)),
            PixelSize(25, 50)
        );
    }

    #[test]
    fn handle_eos_flushes_pending_rate_and_avoids_transient_ended_for_queued_seek() {
        if gst::init().is_err() {
            panic!("gstreamer unavailable");
        }
        let (recorder, sink) = Recorder::new();
        let control = Control::new(sink);
        let shared = Arc::new(Session::new(&OpenRequest::default()));
        lock(&shared.inner).status = PlaybackStatus::Playing;
        let session = SessionId(7);
        let mut active = ActiveSession {
            session,
            path: PathBuf::new(),
            shared: shared.clone(),
            pipeline: None,
            bus: None,
            capsfilter: None,
            audio_sink: None,
            appsink: None,
            metadata: PlaybackMetadata::default(),
            source_size: None,
            duration: Some(Duration::from_secs(10)),
            frame_period: DEFAULT_FRAME_PERIOD,
            rate: rate_value(PlaybackRate::Double),
            rate_setting: PlaybackRate::Double,
            applied_rate: PlaybackRate::Normal,
            transport: Transport::Playing,
            pending: Some(PendingSeek {
                revision: 1,
                target: Duration::from_secs(10),
                mode: SeekMode::Accurate,
                step: false,
                seqnum: gst::Seqnum::next(),
                started: Instant::now(),
            }),
            queued: Some(SeekRequest {
                revision: 2,
                target: Duration::from_secs(3),
                mode: SeekMode::Accurate,
                step: false,
            }),
            eos: false,
            rate_pending: true,
            last_tick: Instant::now(),
            stamp: None,
            last_stamp_check: Instant::now(),
        };

        active.handle_eos(&control);
        assert!(!active.rate_pending);
        assert!(!active.eos);
        assert!(active.transport == Transport::Playing);
        assert!(active.queued.is_none());
        let observed = observe(recorder.drain());
        assert_eq!(observed.seeked, vec![(1, Duration::from_secs(10))]);
        assert!(
            observed
                .states
                .iter()
                .all(|snapshot| snapshot.status != PlaybackStatus::Ended)
        );

        active.pending = Some(PendingSeek {
            revision: 3,
            target: Duration::from_secs(10),
            mode: SeekMode::Accurate,
            step: false,
            seqnum: gst::Seqnum::next(),
            started: Instant::now(),
        });
        active.rate_pending = true;
        active.handle_eos(&control);
        assert!(!active.rate_pending);
        assert!(active.eos);
        assert!(active.transport == Transport::Paused);
        let observed = observe(recorder.drain());
        assert_eq!(observed.seeked, vec![(3, Duration::from_secs(10))]);
        assert!(
            observed
                .states
                .iter()
                .any(|snapshot| snapshot.status == PlaybackStatus::Ended)
        );
    }
}
