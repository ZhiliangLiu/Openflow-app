extern crate gpui_kit as gpui;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::AppHandle;
use app::playback::{
    ExtractionId, ExtractionRequest, ExtractionResult, FrameStep, OpenRequest, PixelSize,
    PlaybackArbiter, PlaybackBackend, PlaybackError, PlaybackEvent, PlaybackEventSink,
    PlaybackRate, PlaybackSnapshot, PlaybackStatus, PlaybackWork, SeekMode, SessionId, VideoPixels,
};
use gpui::{
    App, AppContext as _, Context, Entity, Global, RenderImage, SharedString, Subscription, Window,
};
use tokio::sync::mpsc::error::TrySendError;

use crate::state::UiPreferences;

pub const AUTOPLAY_MAX: Duration = Duration::new(15, 0);
pub const FRAME_SEEK: Duration = Duration::new(5, 0);
pub const INACTIVITY: Duration = Duration::new(2, 0);
pub const LOADING_DELAY: Duration = Duration::new(0, 200_000_000);
pub const DEFAULT_DISPLAY_SIZE: PixelSize = PixelSize(1920, 1080);
const PLAYBACK_CONTROL_LIMIT: usize = 256;
const EXTRACTION_COMPLETION_LIMIT: usize = 64;

#[derive(Default)]
struct PendingEvents {
    state: Option<PlaybackEvent>,
    frame: Option<PlaybackEvent>,
    control: VecDeque<PlaybackEvent>,
}

fn lock_events(pending: &Mutex<PendingEvents>) -> std::sync::MutexGuard<'_, PendingEvents> {
    pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn enqueue(pending: &Mutex<PendingEvents>, event: PlaybackEvent) {
    let mut pending = lock_events(pending);
    match event {
        PlaybackEvent::State(session, _) => {
            let keeps = pending.state.as_ref().is_none_or(|queued| match queued {
                PlaybackEvent::State(queued_session, _) => queued_session.0 <= session.0,
                _ => true,
            });
            if keeps {
                pending.state = Some(event);
            }
        }
        PlaybackEvent::Frame { session, .. } => {
            let keeps = pending.frame.as_ref().is_none_or(|queued| match queued {
                PlaybackEvent::Frame {
                    session: queued_session,
                    ..
                } => queued_session.0 <= session.0,
                _ => true,
            });
            if keeps {
                pending.frame = Some(event);
            }
        }
        PlaybackEvent::Closed(_) | PlaybackEvent::Extracted(..) => {
            evict_superseded_control(&mut pending.control);
            pending.control.push_back(event);
        }
        PlaybackEvent::Seeked { session, .. } | PlaybackEvent::SeekFailed { session, .. } => {
            pending.control.retain(|queued| {
                !matches!(
                    queued,
                    PlaybackEvent::Seeked { session: queued_session, .. }
                        | PlaybackEvent::SeekFailed { session: queued_session, .. }
                        if *queued_session == session
                )
            });
            evict_superseded_control(&mut pending.control);
            pending.control.push_back(event);
        }
        PlaybackEvent::CommandFailed(session, _) => {
            pending.control.retain(|queued| {
                !matches!(
                    queued,
                    PlaybackEvent::CommandFailed(queued_session, _)
                        if *queued_session == session
                )
            });
            evict_superseded_control(&mut pending.control);
            pending.control.push_back(event);
        }
    }
}

fn evict_superseded_control(control: &mut VecDeque<PlaybackEvent>) {
    if control.len() < PLAYBACK_CONTROL_LIMIT {
        return;
    }
    let index = control.iter().position(|queued| {
        !matches!(
            queued,
            PlaybackEvent::Closed(_) | PlaybackEvent::Extracted(..)
        )
    });
    if let Some(index) = index {
        control.remove(index);
        logging::debug!("playback control queue saturated");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackOrigin {
    Viewer,
    Card,
    Canvas,
    Audio,
}

impl PlaybackOrigin {
    fn autoplays(self) -> bool {
        matches!(self, Self::Viewer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackKind {
    Video,
    Audio,
}

#[derive(Clone, Debug)]
pub struct PlaybackSource {
    path: PathBuf,
    label: SharedString,
    origin: PlaybackOrigin,
    display_size: Option<PixelSize>,
}

impl PlaybackSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let label = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| SharedString::from(name.to_owned()))
            .unwrap_or_else(|| SharedString::from("media"));
        Self {
            path,
            label,
            origin: PlaybackOrigin::Viewer,
            display_size: Some(DEFAULT_DISPLAY_SIZE),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn origin(mut self, origin: PlaybackOrigin) -> Self {
        self.origin = origin;
        self
    }

    pub fn display_size(mut self, size: PixelSize) -> Self {
        self.display_size = Some(size);
        self
    }

    pub fn set_display_size(&mut self, size: Option<PixelSize>) {
        self.display_size = size;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn label_ref(&self) -> &SharedString {
        &self.label
    }

    pub fn origin_ref(&self) -> PlaybackOrigin {
        self.origin
    }

    pub fn display_size_ref(&self) -> Option<PixelSize> {
        self.display_size
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoplayPolicy {
    pub autoplay: bool,
    pub looping: bool,
}

pub fn autoplay_policy(
    origin: PlaybackOrigin,
    duration: Option<Duration>,
    reduced_motion: bool,
) -> AutoplayPolicy {
    if !origin.autoplays() || reduced_motion {
        return AutoplayPolicy::default();
    }
    match duration {
        Some(duration) if duration <= AUTOPLAY_MAX => AutoplayPolicy {
            autoplay: true,
            looping: true,
        },
        Some(_) | None => AutoplayPolicy::default(),
    }
}

pub fn loop_default(origin: PlaybackOrigin, duration: Option<Duration>) -> bool {
    origin.autoplays() && duration.is_some_and(|value| value <= AUTOPLAY_MAX)
}

pub fn clamp_duration(position: Duration, duration: Option<Duration>) -> Duration {
    match duration {
        Some(duration) => position.min(duration),
        None => position,
    }
}

pub fn seek_target(
    position: Duration,
    delta: Duration,
    forward: bool,
    duration: Option<Duration>,
) -> Duration {
    let target = if forward {
        position.saturating_add(delta)
    } else {
        position.saturating_sub(delta)
    };
    clamp_duration(target, duration)
}

pub fn frame_period(frame_rate: Option<f64>) -> Duration {
    let rate = frame_rate
        .filter(|value| value.is_finite() && *value > 0.)
        .unwrap_or(30.);
    let nanos = (1_000_000_000. / rate).round().clamp(1., u64::MAX as f64);
    Duration::from_nanos(nanos as u64)
}

pub fn rate_step(rate: PlaybackRate) -> PlaybackRate {
    match rate {
        PlaybackRate::Half => PlaybackRate::Normal,
        PlaybackRate::Normal => PlaybackRate::OneAndHalf,
        PlaybackRate::OneAndHalf => PlaybackRate::Double,
        PlaybackRate::Double => PlaybackRate::Half,
    }
}

pub fn rate_label(rate: PlaybackRate) -> &'static str {
    match rate {
        PlaybackRate::Half => "0.5",
        PlaybackRate::Normal => "1",
        PlaybackRate::OneAndHalf => "1.5",
        PlaybackRate::Double => "2",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackAlertTone {
    Info,
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackRecovery {
    Retry,
    OpenExternal,
    Reveal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackAlert {
    pub tone: PlaybackAlertTone,
    pub message: &'static str,
    pub actions: &'static [PlaybackRecovery],
    pub preserve_poster: bool,
    pub retry: bool,
}

impl PlaybackAlert {
    pub fn for_error(error: &PlaybackError) -> Option<Self> {
        match error {
            PlaybackError::UnsupportedCodec | PlaybackError::MissingPlugin => Some(Self {
                tone: PlaybackAlertTone::Info,
                message: "media.player.codec_unsupported",
                actions: &[PlaybackRecovery::OpenExternal, PlaybackRecovery::Reveal],
                preserve_poster: true,
                retry: false,
            }),
            PlaybackError::FileMissing => Some(Self {
                tone: PlaybackAlertTone::Warning,
                message: "media.player.file_missing",
                actions: &[PlaybackRecovery::Reveal],
                preserve_poster: false,
                retry: false,
            }),
            PlaybackError::FileChanged => Some(Self {
                tone: PlaybackAlertTone::Warning,
                message: "media.player.file_changed",
                actions: &[PlaybackRecovery::Retry],
                preserve_poster: false,
                retry: true,
            }),
            PlaybackError::PermissionDenied => Some(Self {
                tone: PlaybackAlertTone::Warning,
                message: "media.player.no_permission",
                actions: &[PlaybackRecovery::Reveal],
                preserve_poster: false,
                retry: false,
            }),
            PlaybackError::CorruptMedia | PlaybackError::TimedOut => Some(Self {
                tone: PlaybackAlertTone::Warning,
                message: "media.player.interrupted",
                actions: &[PlaybackRecovery::Retry, PlaybackRecovery::OpenExternal],
                preserve_poster: true,
                retry: true,
            }),
            PlaybackError::DeviceLost
            | PlaybackError::OutputUnavailable
            | PlaybackError::Interrupted
            | PlaybackError::BackendUnavailable => Some(Self {
                tone: PlaybackAlertTone::Warning,
                message: "media.player.interrupted",
                actions: &[PlaybackRecovery::Retry, PlaybackRecovery::OpenExternal],
                preserve_poster: true,
                retry: true,
            }),
            PlaybackError::RateUnavailable
            | PlaybackError::Busy
            | PlaybackError::Cancelled
            | PlaybackError::InvalidRequest => None,
        }
    }
}

#[derive(Clone)]
pub(crate) enum DisplayFrame {
    Image(Arc<RenderImage>),
    #[cfg(target_os = "macos")]
    Surface(gpui::SurfaceSource),
}

#[derive(Clone, Debug)]
pub(crate) enum SeekOutcome {
    Seeked,
    Failed(PlaybackError),
}

#[derive(Clone, Debug)]
pub(crate) struct SeekNote {
    pub revision: u64,
    pub outcome: SeekOutcome,
}

type Handler = dyn Fn(&mut Window, &mut App);

pub struct PlaybackSession {
    id: SessionId,
    source: PlaybackSource,
    kind: PlaybackKind,
    snapshot: PlaybackSnapshot,
    revision: u64,
    confirmed_rate: PlaybackRate,
    frame: Option<DisplayFrame>,
    frame_serial: u64,
    frame_revision: u64,
    frame_pts: Option<Duration>,
    still_frame: bool,
    seek_pending: bool,
    seek: Option<SeekNote>,
    command_error: Option<PlaybackError>,
    return_action: Option<Rc<Handler>>,
}

impl PlaybackSession {
    fn new(
        id: SessionId,
        source: PlaybackSource,
        kind: PlaybackKind,
        snapshot: PlaybackSnapshot,
    ) -> Self {
        Self {
            id,
            source,
            kind,
            snapshot,
            revision: 0,
            confirmed_rate: PlaybackRate::Normal,
            frame: None,
            frame_serial: 0,
            frame_revision: 0,
            frame_pts: None,
            still_frame: false,
            seek_pending: false,
            seek: None,
            command_error: None,
            return_action: None,
        }
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    pub fn source(&self) -> &PlaybackSource {
        &self.source
    }

    pub fn kind(&self) -> PlaybackKind {
        self.kind
    }

    pub fn snapshot(&self) -> &PlaybackSnapshot {
        &self.snapshot
    }

    pub(crate) fn frame_serial(&self) -> u64 {
        self.frame_serial
    }

    pub(crate) fn frame(&self) -> Option<&DisplayFrame> {
        self.frame.as_ref()
    }

    pub(crate) fn seek_note(&self) -> Option<&SeekNote> {
        self.seek.as_ref()
    }

    pub(crate) fn command_error(&self) -> Option<&PlaybackError> {
        self.command_error.as_ref()
    }

    fn duration(&self) -> Option<Duration> {
        self.snapshot
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
    }
}

pub struct PlaybackRuntime {
    backend: Option<Arc<dyn PlaybackBackend>>,
    backend_error: Option<PlaybackError>,
    arbiter: PlaybackArbiter,
    sessions: HashMap<SessionId, PlaybackSession>,
    next_session: u64,
    current: Option<SessionId>,
    preferred_volume: f32,
    preferred_muted: bool,
    notifications: u64,
    next_extraction: u64,
    extractions: VecDeque<(ExtractionId, Result<ExtractionResult, PlaybackError>)>,
    preferences_observer: Option<Subscription>,
}

impl PlaybackRuntime {
    fn new() -> Self {
        Self {
            backend: None,
            backend_error: None,
            arbiter: PlaybackArbiter::default(),
            sessions: HashMap::new(),
            next_session: 1,
            current: None,
            preferred_volume: 1.,
            preferred_muted: true,
            notifications: 0,
            next_extraction: 1,
            extractions: VecDeque::new(),
            preferences_observer: None,
        }
    }

    fn follow_preferences(&mut self, preferences: Entity<UiPreferences>, cx: &mut Context<Self>) {
        if self.preferences_observer.is_some() {
            return;
        }
        let (muted, volume) = {
            let preferences = preferences.read(cx);
            (preferences.media_muted(), preferences.media_volume())
        };
        self.remember_audio(muted, volume);
        self.preferences_observer = Some(cx.observe(&preferences, |runtime, preferences, cx| {
            let (muted, volume) = {
                let preferences = preferences.read(cx);
                (preferences.media_muted(), preferences.media_volume())
            };
            runtime.remember_audio(muted, volume);
        }));
    }

    fn attach(
        &mut self,
        backend: Result<Arc<dyn PlaybackBackend>, PlaybackError>,
        mut receiver: tokio::sync::mpsc::Receiver<()>,
        pending: Arc<Mutex<PendingEvents>>,
        cx: &mut Context<Self>,
    ) {
        match backend {
            Ok(backend) => self.backend = Some(backend),
            Err(error) => self.backend_error = Some(error),
        }
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_some() {
                let (state, control, frame) = {
                    let mut pending = lock_events(&pending);
                    (
                        pending.state.take(),
                        std::mem::take(&mut pending.control),
                        pending.frame.take(),
                    )
                };
                let mut events = Vec::with_capacity(control.len() + 2);
                if let Some(state) = state {
                    events.push(state);
                }
                events.extend(control);
                if let Some(frame) = frame {
                    events.push(frame);
                }
                for event in events {
                    if this
                        .update(cx, |runtime, cx| runtime.handle(event, cx))
                        .is_err()
                    {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    pub fn preferred_volume(&self) -> f32 {
        self.preferred_volume
    }

    pub fn preferred_muted(&self) -> bool {
        self.preferred_muted
    }

    pub fn remember_audio(&mut self, muted: bool, volume: f32) {
        self.preferred_muted = muted;
        if volume.is_finite() {
            self.preferred_volume = volume.clamp(0., 1.);
        }
    }

    pub fn session(&self, id: SessionId) -> Option<&PlaybackSession> {
        self.sessions.get(&id)
    }

    pub fn current(&self) -> Option<&PlaybackSession> {
        self.current.and_then(|id| self.sessions.get(&id))
    }

    pub fn current_kind(&self, kind: PlaybackKind) -> Option<&PlaybackSession> {
        self.current
            .filter(|session| {
                self.sessions
                    .get(session)
                    .is_some_and(|entry| entry.kind == kind)
            })
            .and_then(|session| self.sessions.get(&session))
    }

    pub fn notifications(&self) -> u64 {
        self.notifications
    }

    pub fn extract(
        &mut self,
        path: PathBuf,
        request: ExtractionRequest,
        cx: &mut Context<Self>,
    ) -> Option<ExtractionId> {
        let backend = self.backend.clone()?;
        let id = ExtractionId(self.next_extraction);
        self.next_extraction = self.next_extraction.saturating_add(1);
        if let Err(error) = backend.extract(id, path, request) {
            logging::debug!(error = ?error, "playback extraction rejected");
            return None;
        }
        cx.notify();
        Some(id)
    }

    pub fn cancel_extraction(&mut self, id: ExtractionId) {
        if let Some(backend) = self.backend.clone() {
            backend.cancel_extraction(id);
        }
    }

    pub fn take_extraction(
        &mut self,
    ) -> Option<(ExtractionId, Result<ExtractionResult, PlaybackError>)> {
        self.extractions.pop_front()
    }

    pub fn open(
        &mut self,
        source: PlaybackSource,
        kind: PlaybackKind,
        muted: bool,
        looping: bool,
        video_size: Option<PixelSize>,
        cx: &mut Context<Self>,
    ) -> SessionId {
        let id = SessionId(self.next_session);
        self.next_session = self.next_session.saturating_add(1);
        let mut snapshot = PlaybackSnapshot::default();
        snapshot.status = PlaybackStatus::Loading;
        snapshot.volume = self.preferred_volume;
        snapshot.muted = muted;
        snapshot.looping = looping;
        let session = PlaybackSession::new(id, source, kind, snapshot);
        let mut request = OpenRequest::default();
        request.path = session.source.path.clone();
        request.video_size = video_size;
        request.muted = muted;
        request.looping = looping;
        self.sessions.insert(id, session);
        self.current = Some(id);
        for (other_id, other) in &mut self.sessions {
            if *other_id != id && other.snapshot.status != PlaybackStatus::Idle {
                other.snapshot.status = PlaybackStatus::Idle;
                other.frame = None;
                other.still_frame = false;
                other.seek_pending = false;
            }
        }
        let work = self.arbiter.request(id, request);
        self.dispatch(work, cx);
        cx.notify();
        id
    }

    pub fn set_return(&mut self, session: SessionId, action: Rc<Handler>, cx: &mut Context<Self>) {
        if let Some(entry) = self.sessions.get_mut(&session) {
            entry.return_action = Some(action);
        }
        cx.notify();
    }

    pub fn return_action(&self, session: SessionId) -> Option<Rc<Handler>> {
        self.sessions
            .get(&session)
            .and_then(|entry| entry.return_action.clone())
    }

    pub fn close(&mut self, session: SessionId, cx: &mut Context<Self>) {
        self.sessions.remove(&session);
        if self.current == Some(session) {
            self.current = self
                .sessions
                .values()
                .find(|entry| !matches!(entry.snapshot.status, PlaybackStatus::Idle))
                .map(|entry| entry.id);
        }
        let work = self.arbiter.release(session);
        self.dispatch(work, cx);
        cx.notify();
    }

    pub fn play(&mut self, session: SessionId, cx: &mut Context<Self>) {
        self.transport(session, cx, |backend| backend.play(session));
    }

    pub fn pause(&mut self, session: SessionId, cx: &mut Context<Self>) {
        self.transport(session, cx, |backend| backend.pause(session));
    }

    pub fn set_rate(&mut self, session: SessionId, rate: PlaybackRate, cx: &mut Context<Self>) {
        self.transport(session, cx, |backend| backend.set_rate(session, rate));
        if let Some(entry) = self.sessions.get_mut(&session)
            && entry.command_error.is_none()
        {
            entry.snapshot.rate = rate;
        }
    }

    pub fn set_volume(&mut self, session: SessionId, volume: f32, cx: &mut Context<Self>) {
        if !volume.is_finite() {
            self.command_failed(session, PlaybackError::InvalidRequest, cx);
            return;
        }
        let volume = volume.clamp(0., 1.);
        self.transport(session, cx, |backend| backend.set_volume(session, volume));
        if let Some(entry) = self.sessions.get_mut(&session)
            && entry.command_error.is_none()
        {
            entry.snapshot.volume = volume;
        }
    }

    pub fn set_muted(&mut self, session: SessionId, muted: bool, cx: &mut Context<Self>) {
        self.transport(session, cx, |backend| backend.set_muted(session, muted));
        if let Some(entry) = self.sessions.get_mut(&session)
            && entry.command_error.is_none()
        {
            entry.snapshot.muted = muted;
        }
    }

    pub fn set_looping(&mut self, session: SessionId, looping: bool, cx: &mut Context<Self>) {
        self.transport(session, cx, |backend| backend.set_looping(session, looping));
        if let Some(entry) = self.sessions.get_mut(&session)
            && entry.command_error.is_none()
        {
            entry.snapshot.looping = looping;
        }
    }

    pub fn set_video_size(
        &mut self,
        session: SessionId,
        size: Option<PixelSize>,
        cx: &mut Context<Self>,
    ) {
        self.transport(session, cx, |backend| backend.set_video_size(session, size));
    }

    pub fn seek(
        &mut self,
        session: SessionId,
        position: Duration,
        mode: SeekMode,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let duration = self.sessions.get(&session)?.duration();
        let position = clamp_duration(position, duration);
        let revision = {
            let entry = self.sessions.get_mut(&session)?;
            entry.revision = entry.revision.saturating_add(1);
            entry.seek_pending = true;
            entry.still_frame = true;
            entry.frame_revision = entry.revision;
            entry.frame_pts = None;
            entry.seek = None;
            entry.snapshot.position = position;
            entry.revision
        };
        if !self.transport(session, cx, |backend| {
            backend.seek(session, revision, position, mode)
        }) && let Some(entry) = self.sessions.get_mut(&session)
        {
            entry.seek_pending = false;
        }
        Some(revision)
    }

    pub fn step(
        &mut self,
        session: SessionId,
        step: FrameStep,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let revision = {
            let entry = self.sessions.get_mut(&session)?;
            entry.revision = entry.revision.saturating_add(1);
            entry.seek_pending = true;
            entry.still_frame = true;
            entry.frame_revision = entry.revision;
            entry.frame_pts = None;
            entry.seek = None;
            entry.revision
        };
        if !self.transport(session, cx, |backend| backend.step(session, revision, step))
            && let Some(entry) = self.sessions.get_mut(&session)
        {
            entry.seek_pending = false;
        }
        Some(revision)
    }

    pub fn frame_serial(&self, session: SessionId) -> u64 {
        self.sessions
            .get(&session)
            .map(|entry| entry.frame_serial)
            .unwrap_or_default()
    }

    pub(crate) fn pulls_display_frames(&self) -> bool {
        self.backend
            .as_ref()
            .is_some_and(|backend| backend.pulls_display_frames())
    }

    pub(crate) fn pull_display_frame(
        &mut self,
        session: SessionId,
    ) -> Option<(u64, DisplayFrame)> {
        let backend = self.backend.as_ref()?;
        if !backend.pulls_display_frames() || !self.arbiter.accepts(session) {
            return None;
        }
        let entry = self.sessions.get(&session)?;
        if entry.snapshot.status != PlaybackStatus::Playing || entry.seek_pending {
            return None;
        }
        let (pts, pixels) = backend.pull_display_frame(session)?;
        let frame = display_frame(pixels)?;
        let entry = self.sessions.get_mut(&session)?;
        entry.frame = Some(frame.clone());
        entry.frame_pts = Some(pts);
        entry.still_frame = false;
        entry.frame_serial = entry.frame_serial.saturating_add(1);
        Some((entry.frame_serial, frame))
    }

    fn transport(
        &mut self,
        session: SessionId,
        cx: &mut Context<Self>,
        command: impl FnOnce(&Arc<dyn PlaybackBackend>) -> Result<(), PlaybackError>,
    ) -> bool {
        if let Some(entry) = self.sessions.get_mut(&session) {
            entry.command_error = None;
        }
        let result = match (self.backend.clone(), self.backend_error.clone()) {
            (Some(backend), _) => command(&backend),
            (None, Some(error)) => Err(error),
            (None, None) => Err(PlaybackError::BackendUnavailable),
        };
        let succeeded = match result {
            Ok(()) => true,
            Err(error) => {
                self.command_failed(session, error, cx);
                false
            }
        };
        cx.notify();
        succeeded
    }

    fn command_failed(&mut self, session: SessionId, error: PlaybackError, cx: &mut Context<Self>) {
        if let Some(entry) = self.sessions.get_mut(&session) {
            entry.command_error = Some(error);
        }
        cx.notify();
    }

    fn dispatch(&mut self, work: Option<PlaybackWork>, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            if let Some(PlaybackWork::Open(session, _)) = work {
                let error = self
                    .backend_error
                    .clone()
                    .unwrap_or(PlaybackError::BackendUnavailable);
                self.fail_open(session, error, cx);
            }
            return;
        };
        match work {
            Some(PlaybackWork::Open(session, request)) => {
                if let Err(error) = backend.open(session, request) {
                    self.fail_open(session, error, cx);
                }
            }
            Some(PlaybackWork::Close(session)) => backend.close(session),
            None => {}
        }
    }

    fn fail_open(&mut self, session: SessionId, error: PlaybackError, cx: &mut Context<Self>) {
        let next = self.arbiter.closed(session);
        if let Some(entry) = self.sessions.get_mut(&session) {
            entry.snapshot.status = PlaybackStatus::Error;
            entry.snapshot.error = Some(error);
            entry.still_frame = false;
        }
        self.dispatch(next, cx);
        cx.notify();
    }

    fn handle(&mut self, event: PlaybackEvent, cx: &mut Context<Self>) {
        self.notifications = self.notifications.saturating_add(1);
        match event {
            PlaybackEvent::State(session, snapshot) => {
                if !self.arbiter.accepts(session) {
                    return;
                }
                let Some(entry) = self.sessions.get_mut(&session) else {
                    return;
                };
                if snapshot.revision < entry.snapshot.revision {
                    return;
                }
                entry.confirmed_rate = snapshot.rate;
                entry.snapshot = snapshot;
                if entry.snapshot.status == PlaybackStatus::Playing {
                    entry.still_frame = false;
                }
                if entry.snapshot.status == PlaybackStatus::Idle {
                    entry.seek_pending = false;
                }
            }
            PlaybackEvent::Frame {
                session,
                revision,
                pts,
                pixels,
            } => {
                if !self.arbiter.accepts(session) {
                    return;
                }
                let Some(entry) = self.sessions.get_mut(&session) else {
                    return;
                };
                if revision < entry.frame_revision {
                    return;
                }
                if revision == entry.frame_revision
                    && entry.frame_pts.is_some_and(|last| pts <= last)
                    && entry.frame_serial > 0
                {
                    return;
                }
                if matches!(
                    entry.snapshot.status,
                    PlaybackStatus::Paused | PlaybackStatus::Ended
                ) && !entry.still_frame
                {
                    return;
                }
                if entry.snapshot.status == PlaybackStatus::Error {
                    return;
                }
                let Some(frame) = display_frame(pixels) else {
                    return;
                };
                entry.frame_revision = revision;
                entry.frame_pts = Some(pts);
                entry.still_frame = false;
                entry.frame = Some(frame);
                entry.frame_serial = entry.frame_serial.saturating_add(1);
            }
            PlaybackEvent::Seeked {
                session,
                revision,
                position,
            } => {
                if !self.arbiter.accepts(session) {
                    return;
                }
                let Some(entry) = self.sessions.get_mut(&session) else {
                    return;
                };
                if revision < entry.revision {
                    return;
                }
                entry.seek_pending = false;
                entry.snapshot.position = position;
                entry.snapshot.revision = revision;
                entry.seek = Some(SeekNote {
                    revision,
                    outcome: SeekOutcome::Seeked,
                });
                entry.still_frame = true;
            }
            PlaybackEvent::SeekFailed {
                session,
                revision,
                error,
            } => {
                if !self.arbiter.accepts(session) {
                    return;
                }
                let Some(entry) = self.sessions.get_mut(&session) else {
                    return;
                };
                if revision < entry.revision {
                    return;
                }
                entry.seek_pending = false;
                entry.seek = Some(SeekNote {
                    revision,
                    outcome: SeekOutcome::Failed(error),
                });
                entry.still_frame = false;
            }
            PlaybackEvent::CommandFailed(session, error) => {
                if !self.arbiter.accepts(session) {
                    return;
                }
                let Some(entry) = self.sessions.get_mut(&session) else {
                    return;
                };
                if let PlaybackError::RateUnavailable = error {
                    entry.snapshot.rate = entry.confirmed_rate;
                }
                entry.command_error = Some(error);
            }
            PlaybackEvent::Closed(session) => {
                let next = self.arbiter.closed(session);
                self.dispatch(next, cx);
            }
            PlaybackEvent::Extracted(id, result) => {
                if self.extractions.len() >= EXTRACTION_COMPLETION_LIMIT {
                    self.extractions.pop_front();
                    logging::debug!("playback extraction completions saturated");
                }
                self.extractions.push_back((id, result));
            }
        }
        cx.notify();
    }
}

fn display_frame(pixels: VideoPixels) -> Option<DisplayFrame> {
    match pixels {
        VideoPixels::Bgra(frame) => {
            let (PixelSize(width, height), bytes) = frame.into_parts();
            let buffer = image::RgbaImage::from_raw(width, height, bytes)?;
            let frame = image::Frame::new(buffer);
            Some(DisplayFrame::Image(Arc::new(RenderImage::new(vec![frame]))))
        }
        #[cfg(target_os = "macos")]
        VideoPixels::MacSurface(surface) => {
            Some(DisplayFrame::Surface(surface.into_pixel_buffer().into()))
        }
    }
}

pub struct PlaybackState {
    runtime: Entity<PlaybackRuntime>,
}

impl Global for PlaybackState {}

impl PlaybackState {
    pub fn ensure(cx: &mut App) -> Entity<PlaybackRuntime> {
        if let Some(state) = cx.try_global::<PlaybackState>() {
            let runtime = state.runtime.clone();
            let follows_preferences = runtime.read(cx).preferences_observer.is_some();
            if !follows_preferences && let Some(preferences) = UiPreferences::global(cx) {
                runtime.update(cx, |runtime, cx| {
                    runtime.follow_preferences(preferences, cx);
                });
            }
            return runtime;
        }
        if cx.is_test() {
            return Self::install_with_backend(cx, |sink| {
                Ok(Arc::new(app::playback::FakePlaybackBackend::new(sink)))
            });
        }
        Self::install_with_backend(cx, app::playback::native_backend)
    }

    pub fn install_with_backend(
        cx: &mut App,
        create: impl FnOnce(PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError>,
    ) -> Entity<PlaybackRuntime> {
        if let Some(state) = cx.try_global::<PlaybackState>() {
            return state.runtime.clone();
        }
        let pending: Arc<Mutex<PendingEvents>> = Arc::new(Mutex::new(PendingEvents::default()));
        let (wake, receiver) = tokio::sync::mpsc::channel::<()>(1);
        let sink_pending = pending.clone();
        let sink: PlaybackEventSink = Arc::new(move |event| {
            enqueue(&sink_pending, event);
            match wake.try_send(()) {
                Ok(()) | Err(TrySendError::Full(())) => {}
                Err(TrySendError::Closed(())) => {
                    logging::debug!("playback wake unavailable");
                }
            }
        });
        let backend = create(sink);
        let runtime = cx.new(|_| PlaybackRuntime::new());
        runtime.update(cx, |runtime, cx| {
            runtime.attach(backend, receiver, pending, cx)
        });
        cx.set_global(PlaybackState {
            runtime: runtime.clone(),
        });
        if let Some(preferences) = UiPreferences::global(cx) {
            runtime.update(cx, |runtime, cx| {
                runtime.follow_preferences(preferences, cx);
            });
        }
        runtime
    }

    pub fn runtime(cx: &App) -> Option<Entity<PlaybackRuntime>> {
        cx.try_global::<PlaybackState>()
            .map(|state| state.runtime.clone())
    }

    pub fn current_snapshot(
        cx: &App,
        kind: PlaybackKind,
    ) -> Option<(SharedString, PlaybackSnapshot)> {
        let runtime = Self::runtime(cx)?;
        let runtime = runtime.read(cx);
        let session = runtime.current_kind(kind)?;
        Some((session.source.label_ref().clone(), session.snapshot.clone()))
    }

    pub fn current_source_snapshot(
        cx: &App,
        kind: PlaybackKind,
    ) -> Option<(PathBuf, SharedString, PlaybackSnapshot)> {
        let runtime = Self::runtime(cx)?;
        let runtime = runtime.read(cx);
        let session = runtime.current_kind(kind)?;
        Some((
            session.source.path().to_path_buf(),
            session.source.label_ref().clone(),
            session.snapshot.clone(),
        ))
    }
}

pub async fn resolve_source_path(
    app: Option<&AppHandle>,
    source: &super::frame::MediaSource,
) -> Option<PathBuf> {
    use super::frame::MediaSource;
    match source {
        MediaSource::Asset(path) => app?
            .asset_file_source(path)
            .await
            .ok()
            .map(|source| source.absolute_path().to_path_buf()),
        MediaSource::ProjectFile(path) => app?
            .project_file_source(path)
            .await
            .ok()
            .map(|source| source.absolute_path().to_path_buf()),
        MediaSource::LocalFile(path) => Some(path.clone()),
        MediaSource::Encoded(_) | MediaSource::Placeholder(_) => None,
    }
}

pub async fn open_external_source(
    app: &AppHandle,
    source: &super::frame::MediaSource,
) -> Result<(), app::AppError> {
    use super::frame::MediaSource;
    match source {
        MediaSource::Asset(path) => app.open_asset_external(path).await,
        MediaSource::ProjectFile(path) => app.open_project_external(path).await,
        MediaSource::LocalFile(path) => app.open_media_path(path.clone()).await,
        MediaSource::Encoded(_) | MediaSource::Placeholder(_) => Err(app::AppError::new(
            app::ErrorCode::from_static("app.invalid_path"),
        )),
    }
}

pub async fn reveal_source(
    app: &AppHandle,
    source: &super::frame::MediaSource,
) -> Result<(), app::AppError> {
    use super::frame::MediaSource;
    match source {
        MediaSource::Asset(path) => {
            let source = app.asset_file_source(path).await?;
            app.reveal_storage_path(source.absolute_path().to_path_buf())
                .await
        }
        MediaSource::ProjectFile(path) => app.reveal_project_entry(path).await,
        MediaSource::LocalFile(path) => app.reveal_storage_path(path.clone()).await,
        MediaSource::Encoded(_) | MediaSource::Placeholder(_) => Err(app::AppError::new(
            app::ErrorCode::from_static("app.invalid_path"),
        )),
    }
}

pub(crate) fn persist_audio_preference(muted: bool, volume: f32, cx: &mut App) {
    let Some(preferences) = UiPreferences::global(cx) else {
        return;
    };
    preferences.update(cx, |preferences, cx| {
        preferences.set_media_audio(muted, volume, cx);
    });
}

pub fn stop_current(cx: &mut App) {
    let Some(runtime) = PlaybackState::runtime(cx) else {
        return;
    };
    let current = runtime.read(cx).current().map(|session| session.id());
    if let Some(session) = current {
        runtime.update(cx, |runtime, cx| runtime.close(session, cx));
    }
}

pub fn stop_matching_path(cx: &mut App, relative: &Path) {
    let Some(runtime) = PlaybackState::runtime(cx) else {
        return;
    };
    let current = runtime
        .read(cx)
        .current()
        .map(|session| (session.id(), session.source().path().to_path_buf()));
    let Some((session, path)) = current else {
        return;
    };
    if path.ends_with(relative) {
        runtime.update(cx, |runtime, cx| runtime.close(session, cx));
    }
}

pub(crate) fn drop_display_frame(frame: Option<DisplayFrame>, cx: &mut App) {
    if let Some(DisplayFrame::Image(image)) = frame {
        cx.drop_image(image, None);
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use app::playback::FakePlaybackBackend;

    use super::gpui::{App, Entity};
    use super::{PlaybackRuntime, PlaybackState};

    pub(crate) fn install(cx: &mut App) -> (Entity<PlaybackRuntime>, Arc<FakePlaybackBackend>) {
        let slot: Rc<RefCell<Option<Arc<FakePlaybackBackend>>>> = Rc::new(RefCell::new(None));
        let captured = slot.clone();
        let runtime = PlaybackState::install_with_backend(cx, move |sink| {
            let fake = Arc::new(FakePlaybackBackend::new(sink));
            *captured.borrow_mut() = Some(fake.clone());
            Ok(fake)
        });
        let fake = slot.borrow().clone().expect("fake playback backend");
        (runtime, fake)
    }

    pub(crate) fn metadata(
        duration: Option<std::time::Duration>,
    ) -> app::playback::PlaybackMetadata {
        let mut metadata = app::playback::PlaybackMetadata::default();
        metadata.duration = duration;
        let mut video = app::playback::VideoMetadata::default();
        video.size = Some(app::playback::PixelSize(640, 360));
        video.frame_rate = Some(30.);
        metadata.video = Some(video);
        let mut audio = app::playback::AudioMetadata::default();
        audio.sample_rate = Some(48_000);
        audio.channels = Some(2);
        metadata.audio = Some(audio);
        metadata
    }

    pub(crate) fn audio_metadata(
        duration: Option<std::time::Duration>,
    ) -> app::playback::PlaybackMetadata {
        let mut metadata = app::playback::PlaybackMetadata::default();
        metadata.duration = duration;
        let mut audio = app::playback::AudioMetadata::default();
        audio.sample_rate = Some(48_000);
        audio.channels = Some(2);
        metadata.audio = Some(audio);
        metadata
    }

    pub(crate) fn install_theme(cx: &mut App) {
        super::gpui::init(cx);
        theme::install(
            theme::ThemeRegistry::with_builtins().resolve(&theme::ThemePreference::default(), None),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_ever_playback_preference_is_muted() {
        let runtime = PlaybackRuntime::new();
        assert!(runtime.preferred_muted());
        assert_eq!(runtime.preferred_volume(), 1.);
    }

    #[test]
    fn new_source_requests_a_default_frame_target() {
        let source = PlaybackSource::new("/media/clip.webm");
        assert_eq!(source.display_size_ref(), Some(DEFAULT_DISPLAY_SIZE));
        let mut suspended = PlaybackSource::new("/media/clip.webm");
        suspended.set_display_size(None);
        assert_eq!(suspended.display_size_ref(), None);
    }

    #[test]
    fn saturated_control_queue_still_keeps_close_completions() {
        let pending = Mutex::new(PendingEvents::default());
        for session in 0..(PLAYBACK_CONTROL_LIMIT as u64 + 64) {
            enqueue(
                &pending,
                PlaybackEvent::Seeked {
                    session: SessionId(session),
                    revision: 0,
                    position: Duration::ZERO,
                },
            );
        }
        enqueue(&pending, PlaybackEvent::Closed(SessionId(u64::MAX)));
        let pending = lock_events(&pending);
        assert!(pending.control.len() <= PLAYBACK_CONTROL_LIMIT);
        assert!(
            pending.control.iter().any(
                |event| matches!(event, PlaybackEvent::Closed(SessionId(id)) if *id == u64::MAX)
            )
        );
    }

    #[test]
    fn stale_session_state_does_not_replace_a_newer_state() {
        let pending = Mutex::new(PendingEvents::default());
        enqueue(
            &pending,
            PlaybackEvent::State(SessionId(2), PlaybackSnapshot::default()),
        );
        enqueue(
            &pending,
            PlaybackEvent::State(SessionId(1), PlaybackSnapshot::default()),
        );
        let pending = lock_events(&pending);
        assert!(
            matches!(&pending.state, Some(PlaybackEvent::State(SessionId(2), _))),
            "newer session state survived"
        );
    }

    #[gpui_kit::test]
    fn lifecycle_stops_only_the_matching_source(cx: &mut gpui::TestAppContext) {
        let (runtime, fake) = cx.update(test_support::install);
        let first = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(
                    PlaybackSource::new("/media/voice.wav").origin(PlaybackOrigin::Audio),
                    PlaybackKind::Audio,
                    false,
                    false,
                    None,
                    cx,
                )
            })
        });
        fake.complete_open(
            first,
            Ok(test_support::audio_metadata(Some(Duration::new(30, 0)))),
        );
        cx.run_until_parked();
        cx.update(|cx| stop_matching_path(cx, std::path::Path::new("other.wav")));
        assert!(cx.update(|cx| runtime.read(cx).session(first).is_some()));
        cx.update(|cx| stop_matching_path(cx, std::path::Path::new("voice.wav")));
        assert!(cx.update(|cx| runtime.read(cx).session(first).is_none()));

        let second = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(
                    PlaybackSource::new("/media/theme.wav").origin(PlaybackOrigin::Audio),
                    PlaybackKind::Audio,
                    false,
                    false,
                    None,
                    cx,
                )
            })
        });
        fake.complete_open(
            second,
            Ok(test_support::audio_metadata(Some(Duration::new(30, 0)))),
        );
        cx.run_until_parked();
        cx.update(stop_current);
        assert!(cx.update(|cx| runtime.read(cx).current().is_none()));
    }

    #[gpui_kit::test]
    fn pulled_display_frame_updates_frame_serial_while_playing(cx: &mut gpui::TestAppContext) {
        let (runtime, fake) = cx.update(test_support::install);
        fake.set_pulls_display_frames(true);
        let session = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(
                    PlaybackSource::new("/media/clip.webm"),
                    PlaybackKind::Video,
                    false,
                    false,
                    Some(PixelSize(640, 360)),
                    cx,
                )
            })
        });
        fake.complete_open(session, Ok(test_support::metadata(Some(Duration::new(5, 0)))));
        cx.run_until_parked();
        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| runtime.play(session, cx));
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| runtime.read(cx).pulls_display_frames()));
        let before = cx.update(|cx| runtime.read(cx).frame_serial(session));
        let notifications = cx.update(|cx| runtime.read(cx).notifications());
        fake.queue_display_frame(session, Duration::from_millis(80));
        let pulled = cx.update(|cx| {
            runtime.update(cx, |runtime, _| runtime.pull_display_frame(session))
        });
        let (serial, _frame) = pulled.expect("pulled frame");
        assert_eq!(serial, before + 1);
        assert_eq!(
            cx.update(|cx| runtime.read(cx).frame_serial(session)),
            serial
        );
        assert_eq!(
            cx.update(|cx| runtime.read(cx).notifications()),
            notifications
        );
    }

    #[gpui_kit::test]
    fn display_pull_returns_none_while_paused_or_seeking(cx: &mut gpui::TestAppContext) {
        let (runtime, fake) = cx.update(test_support::install);
        fake.set_pulls_display_frames(true);
        let session = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(
                    PlaybackSource::new("/media/clip.webm"),
                    PlaybackKind::Video,
                    false,
                    false,
                    Some(PixelSize(640, 360)),
                    cx,
                )
            })
        });
        fake.complete_open(session, Ok(test_support::metadata(Some(Duration::new(5, 0)))));
        cx.run_until_parked();
        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| runtime.play(session, cx));
        });
        cx.run_until_parked();
        fake.queue_display_frame(session, Duration::from_millis(80));
        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| runtime.pause(session, cx));
        });
        cx.run_until_parked();
        let paused = cx.update(|cx| {
            runtime.update(cx, |runtime, _| runtime.pull_display_frame(session))
        });
        assert!(paused.is_none());

        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| runtime.play(session, cx));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.seek(session, Duration::from_millis(500), SeekMode::Accurate, cx);
            });
        });
        let seeking = cx.update(|cx| {
            runtime.update(cx, |runtime, _| runtime.pull_display_frame(session))
        });
        assert!(seeking.is_none());
        cx.run_until_parked();
        let resumed = cx.update(|cx| {
            runtime.update(cx, |runtime, _| runtime.pull_display_frame(session))
        });
        assert!(resumed.is_some());
    }

    #[gpui_kit::test]
    fn pulled_display_frame_accepts_lower_pts_after_loop_restart(cx: &mut gpui::TestAppContext) {
        let (runtime, fake) = cx.update(test_support::install);
        fake.set_pulls_display_frames(true);
        let session = cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.open(
                    PlaybackSource::new("/media/clip.webm"),
                    PlaybackKind::Video,
                    false,
                    false,
                    Some(PixelSize(640, 360)),
                    cx,
                )
            })
        });
        fake.complete_open(session, Ok(test_support::metadata(Some(Duration::new(5, 0)))));
        cx.run_until_parked();
        cx.update(|cx| {
            runtime.update(cx, |runtime, cx| {
                runtime.set_looping(session, true, cx);
                runtime.play(session, cx);
            });
        });
        cx.run_until_parked();
        fake.queue_display_frame(session, Duration::from_millis(400));
        let (first_serial, _first_frame) = cx
            .update(|cx| runtime.update(cx, |runtime, _| runtime.pull_display_frame(session)))
            .expect("first pulled frame");
        fake.advance(Duration::new(5, 0));
        cx.run_until_parked();
        fake.queue_display_frame(session, Duration::from_millis(40));
        let (second_serial, _second_frame) = cx
            .update(|cx| runtime.update(cx, |runtime, _| runtime.pull_display_frame(session)))
            .expect("loop restart frame");
        assert_eq!(second_serial, first_serial + 1);
        assert_eq!(
            cx.update(|cx| runtime.read(cx).frame_serial(session)),
            second_serial
        );
    }
}
