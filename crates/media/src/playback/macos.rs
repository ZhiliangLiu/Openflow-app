use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread, ClassType, MainThreadMarker, Message};
use objc2_av_foundation::{
    AVAsset, AVAssetImageGenerator, AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput,
    AVAssetTrack, AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem, AVPlayerItemStatus,
    AVPlayerItemVideoOutput, AVURLAsset,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFRetained, CFRunLoop, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreateWithData, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMTime, kCMSampleAttachmentKey_DoNotDisplay,
};
use objc2_core_video::{
    CVGetCurrentHostTime, CVGetHostClockFrequency, CVPixelBuffer,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use super::{
    AudioMetadata, BgraFrame, ExtractionId, ExtractionRequest, ExtractionResult, FrameStep,
    OpenRequest, PixelSize, PlaybackBackend, PlaybackError, PlaybackEvent, PlaybackEventSink,
    PlaybackMetadata, PlaybackRate, PlaybackSnapshot, PlaybackStatus, SeekMode, SessionId,
    VideoMetadata, VideoPixels, valid_extraction_request,
};
use crate::contracts::{
    AudioFacts, ExtractedFrame, FrameExtractionRequest, FrameSchedule, MediaFactRequest,
    MediaFacts, MediaFactsBackend, MediaType, media_type_for_mime, mime_type_for_path,
    trim_frame_times_to_display,
};
use types::CancellationToken;

const MAIN_LOOP_ACTIVE: Duration = Duration::from_millis(10);
const MAIN_LOOP_IDLE: Duration = Duration::from_millis(200);
const STATE_PUBLISH_INTERVAL: Duration = Duration::from_millis(100);
const PREROLL_TIMEOUT: Duration = Duration::from_millis(500);
const MAIN_DISPATCH_TIMEOUT: Duration = Duration::from_secs(2);
const EXTRACTION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_VIDEO_WIDTH: u32 = 3840;
const MAX_VIDEO_HEIGHT: u32 = 2160;
const MAX_EXTRACTION_WAITING: usize = 16;
const MAX_COMMAND_BATCH: usize = 64;
const LINEAR_PCM_FORMAT: u32 = 0x6C70_636D;
const BLACK_LUMA_LIMIT: u32 = 8;

static LIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);
static LIVE_OUTPUTS: AtomicUsize = AtomicUsize::new(0);
static LIVE_SURFACES: AtomicUsize = AtomicUsize::new(0);
static NEXT_MAIN_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static MAIN_OBJECTS: RefCell<HashMap<u64, MainObjects>> = RefCell::new(HashMap::new());
}

pub struct MacVideoSurface {
    buffer: CFRetained<CVPixelBuffer>,
    lease: SurfaceLease,
}

struct SurfaceLease;

impl SurfaceLease {
    fn acquire() -> Self {
        LIVE_SURFACES.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for SurfaceLease {
    fn drop(&mut self) {
        LIVE_SURFACES.fetch_sub(1, Ordering::SeqCst);
    }
}

impl MacVideoSurface {
    fn new(buffer: CFRetained<CVPixelBuffer>) -> Self {
        Self {
            buffer,
            lease: SurfaceLease::acquire(),
        }
    }

    pub fn into_pixel_buffer(self) -> CFRetained<CVPixelBuffer> {
        let Self { buffer, lease } = self;
        drop(lease);
        buffer
    }
}

unsafe impl Send for MacVideoSurface {}

struct MainObjects {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    #[expect(
        dead_code,
        reason = "retains the asset for the lifetime of the player item"
    )]
    asset: Retained<AVURLAsset>,
    video_output: bool,
    session: SessionId,
}

impl Drop for MainObjects {
    fn drop(&mut self) {
        LIVE_SESSIONS.fetch_sub(1, Ordering::SeqCst);
        if self.video_output {
            LIVE_OUTPUTS.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct MainHandle {
    id: u64,
    released: bool,
}

impl MainHandle {
    fn release(&mut self, wait: bool) -> Result<(), PlaybackError> {
        if self.released {
            return Ok(());
        }
        release_on_main(self.id, wait)?;
        self.released = true;
        Ok(())
    }
}

impl Drop for MainHandle {
    fn drop(&mut self) {
        if !self.released {
            self.released = true;
            if let Err(error) = release_on_main(self.id, false) {
                logging::debug!(?error, "macos playback drop release failed");
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemStatus {
    Unknown,
    ReadyToPlay,
    Failed,
}

struct Native {
    handle: MainHandle,
    path: PathBuf,
    frame_times: Option<Vec<Duration>>,
    last_frame_pts: Option<Duration>,
}

impl Native {
    fn seek(
        &self,
        target: Duration,
        mode: SeekMode,
        commands: mpsc::Sender<Command>,
        session: SessionId,
        revision: u64,
    ) -> Result<(), PlaybackError> {
        with_main_objects(self.handle.id, move |objects| {
            let handler = seek_handler(commands, session, revision, target);
            let tolerance = match mode {
                SeekMode::Keyframe => unsafe { objc2_core_media::kCMTimePositiveInfinity },
                SeekMode::Accurate => zero_time(),
            };
            unsafe {
                objects
                    .player
                    .seekToTime_toleranceBefore_toleranceAfter_completionHandler(
                        cm_time(target),
                        tolerance,
                        tolerance,
                        &handler,
                    );
            }
        })
    }

    fn seek_to_zero(&self) -> Result<(), PlaybackError> {
        with_main_objects(self.handle.id, |objects| unsafe {
            objects.player.seekToTime(zero_time());
        })
    }

    fn set_rate(&self, rate: f32) -> Result<(), PlaybackError> {
        with_main_objects(self.handle.id, move |objects| unsafe {
            objects.player.setRate(rate);
        })
    }

    fn loop_restart(&self, rate: f32) -> Result<(), PlaybackError> {
        with_main_objects(self.handle.id, move |objects| unsafe {
            objects.player.seekToTime(zero_time());
            objects.player.setRate(rate);
        })
    }

    fn pause(&self) -> Result<(), PlaybackError> {
        with_main_objects(self.handle.id, |objects| unsafe {
            objects.player.pause();
        })
    }

    fn pause_and_time(&self) -> Result<Duration, PlaybackError> {
        with_main_objects(self.handle.id, |objects| {
            unsafe {
                objects.player.pause();
            }
            duration_from_seconds(cm_seconds(unsafe { objects.item.currentTime() }))
                .unwrap_or(Duration::ZERO)
        })
    }

    fn set_volume(&self, volume: f32) {
        if let Err(error) = with_main_objects(self.handle.id, move |objects| unsafe {
            objects.player.setVolume(volume);
        }) {
            logging::debug!(?error, "macos playback set_volume failed");
        }
    }

    fn set_muted(&self, muted: bool) {
        if let Err(error) = with_main_objects(self.handle.id, move |objects| unsafe {
            objects.player.setMuted(muted);
        }) {
            logging::debug!(?error, "macos playback set_muted failed");
        }
    }

    fn item_state(&self) -> Option<(ItemStatus, bool, Duration)> {
        with_main_objects(self.handle.id, |objects| {
            let status = match unsafe { objects.item.status() } {
                AVPlayerItemStatus::ReadyToPlay => ItemStatus::ReadyToPlay,
                AVPlayerItemStatus::Failed => ItemStatus::Failed,
                _ => ItemStatus::Unknown,
            };
            let time_control = unsafe { objects.player.timeControlStatus() };
            let waiting = time_control
                == objc2_av_foundation::AVPlayerTimeControlStatus::WaitingToPlayAtSpecifiedRate;
            let position = duration_from_seconds(cm_seconds(unsafe { objects.item.currentTime() }))
                .unwrap_or(Duration::ZERO);
            (status, waiting, position)
        })
        .ok()
    }

    fn copy_frame(&self) -> Option<(Duration, MacVideoSurface)> {
        with_main_objects(self.handle.id, |objects| {
            let item_time = unsafe { objects.item.currentTime() };
            copy_buffer_at(objects, item_time)
        })
        .ok()
        .flatten()
    }

    fn frame_times(&mut self) -> &[Duration] {
        if self.frame_times.is_none() {
            let times = local_asset(&self.path, true)
                .map(|asset| read_frame_times(asset.as_super()))
                .unwrap_or_default();
            self.frame_times = Some(times);
        }
        self.frame_times.as_deref().unwrap_or(&[])
    }
}

#[doc(hidden)]
pub fn live_resource_counts() -> (usize, usize, usize) {
    (
        LIVE_SESSIONS.load(Ordering::SeqCst),
        LIVE_OUTPUTS.load(Ordering::SeqCst),
        LIVE_SURFACES.load(Ordering::SeqCst),
    )
}

struct Preroll {
    revision: u64,
    deadline: Instant,
}

struct Live {
    session: SessionId,
    status: PlaybackStatus,
    revision: u64,
    position: Duration,
    rate: PlaybackRate,
    volume: f32,
    muted: bool,
    looping: bool,
    loop_restarting: bool,
    video_enabled: bool,
    buffering: bool,
    metadata: Option<Arc<PlaybackMetadata>>,
    error: Option<PlaybackError>,
    native: Option<Native>,
    preroll: Option<Preroll>,
    last_state_publish: Instant,
}

impl Live {
    fn new(session: SessionId, request: &OpenRequest) -> Self {
        Self {
            session,
            status: PlaybackStatus::Loading,
            revision: 0,
            position: Duration::ZERO,
            rate: PlaybackRate::Normal,
            volume: 1.0,
            muted: request.muted,
            looping: request.looping,
            loop_restarting: false,
            video_enabled: request.video_size.is_some(),
            buffering: false,
            metadata: None,
            error: None,
            native: None,
            preroll: None,
            last_state_publish: Instant::now(),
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
            buffering: self.buffering,
            error: self.error.clone(),
        }
    }

    fn duration(&self) -> Option<Duration> {
        self.metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
    }

    fn fail(&mut self, error: PlaybackError, events: &mut Vec<PlaybackEvent>) {
        self.status = PlaybackStatus::Error;
        self.error = Some(error);
        self.buffering = false;
        self.loop_restarting = false;
        self.preroll = None;
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
    }

    fn play(&mut self, events: &mut Vec<PlaybackEvent>) -> Result<(), PlaybackError> {
        match self.status {
            PlaybackStatus::Ready | PlaybackStatus::Paused => {}
            PlaybackStatus::Ended => {
                if let Some(native) = self.native.as_mut() {
                    native.seek_to_zero()?;
                    native.last_frame_pts = None;
                }
                self.position = Duration::ZERO;
            }
            PlaybackStatus::Playing => return Ok(()),
            PlaybackStatus::Idle | PlaybackStatus::Loading | PlaybackStatus::Error => {
                return Err(PlaybackError::InvalidRequest);
            }
        }
        let Some(native) = self.native.as_ref() else {
            return Err(PlaybackError::InvalidRequest);
        };
        native.set_rate(rate_value(self.rate))?;
        self.status = PlaybackStatus::Playing;
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
        Ok(())
    }

    fn pause(&mut self, events: &mut Vec<PlaybackEvent>) -> Result<(), PlaybackError> {
        match self.status {
            PlaybackStatus::Playing => {}
            PlaybackStatus::Paused => return Ok(()),
            PlaybackStatus::Idle
            | PlaybackStatus::Loading
            | PlaybackStatus::Ready
            | PlaybackStatus::Ended
            | PlaybackStatus::Error => return Err(PlaybackError::InvalidRequest),
        }
        let Some(native) = self.native.as_ref() else {
            return Err(PlaybackError::InvalidRequest);
        };
        self.position = native.pause_and_time()?;
        self.status = PlaybackStatus::Paused;
        self.buffering = false;
        self.loop_restarting = false;
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
        Ok(())
    }

    fn seek(
        &mut self,
        revision: u64,
        time: Duration,
        mode: SeekMode,
        commands: &mpsc::Sender<Command>,
        events: &mut Vec<PlaybackEvent>,
    ) {
        if revision <= self.revision {
            return;
        }
        self.revision = revision;
        self.loop_restarting = false;
        self.preroll = None;
        let target = clamp_duration(time, self.duration());
        let Some(native) = self.native.as_ref() else {
            events.push(PlaybackEvent::SeekFailed {
                session: self.session,
                revision,
                error: PlaybackError::InvalidRequest,
            });
            return;
        };
        if let Err(error) = native.seek(target, mode, commands.clone(), self.session, revision) {
            events.push(PlaybackEvent::SeekFailed {
                session: self.session,
                revision,
                error,
            });
        }
    }

    fn step(
        &mut self,
        revision: u64,
        step: FrameStep,
        commands: &mpsc::Sender<Command>,
        events: &mut Vec<PlaybackEvent>,
    ) {
        if revision <= self.revision {
            return;
        }
        self.revision = revision;
        self.loop_restarting = false;
        self.preroll = None;
        let target = {
            let Some(native) = self.native.as_mut() else {
                events.push(PlaybackEvent::SeekFailed {
                    session: self.session,
                    revision,
                    error: PlaybackError::InvalidRequest,
                });
                return;
            };
            let current = self.position;
            let times = native.frame_times();
            match adjacent_frame(times, current, step) {
                Some(target) => target,
                None => {
                    events.push(PlaybackEvent::SeekFailed {
                        session: self.session,
                        revision,
                        error: PlaybackError::CorruptMedia,
                    });
                    return;
                }
            }
        };
        if self.status == PlaybackStatus::Playing {
            if let Some(native) = self.native.as_ref()
                && let Err(error) = native.pause()
            {
                logging::debug!(?error, "macos playback step pause failed");
            }
            self.status = PlaybackStatus::Paused;
            self.buffering = false;
            events.push(PlaybackEvent::State(self.session, self.snapshot()));
        }
        let Some(native) = self.native.as_ref() else {
            return;
        };
        if let Err(error) = native.seek(
            target,
            SeekMode::Accurate,
            commands.clone(),
            self.session,
            revision,
        ) {
            events.push(PlaybackEvent::SeekFailed {
                session: self.session,
                revision,
                error,
            });
        }
    }

    fn complete_seek(
        &mut self,
        revision: u64,
        position: Duration,
        finished: bool,
        events: &mut Vec<PlaybackEvent>,
    ) {
        if revision != self.revision {
            return;
        }
        if !finished {
            events.push(PlaybackEvent::SeekFailed {
                session: self.session,
                revision,
                error: PlaybackError::Interrupted,
            });
            return;
        }
        self.position = clamp_duration(position, self.duration());
        if let Some(native) = self.native.as_mut() {
            native.last_frame_pts = None;
        }
        events.push(PlaybackEvent::Seeked {
            session: self.session,
            revision,
            position: self.position,
        });
        if self.video_enabled
            && self
                .metadata
                .as_ref()
                .is_some_and(|metadata| metadata.video.is_some())
        {
            self.preroll = Some(Preroll {
                revision,
                deadline: Instant::now() + PREROLL_TIMEOUT,
            });
        }
    }

    fn tick(&mut self, events: &mut Vec<PlaybackEvent>) {
        if self.native.is_none() || self.status == PlaybackStatus::Error {
            return;
        }
        let Some((item_status, waiting, position)) =
            self.native.as_ref().and_then(Native::item_state)
        else {
            return;
        };
        if item_status == ItemStatus::Failed {
            self.fail(PlaybackError::CorruptMedia, events);
            return;
        }
        match self.status {
            PlaybackStatus::Loading => self.tick_loading(item_status, events),
            PlaybackStatus::Playing => self.tick_playing(waiting, position, events),
            PlaybackStatus::Idle
            | PlaybackStatus::Ready
            | PlaybackStatus::Paused
            | PlaybackStatus::Ended
            | PlaybackStatus::Error => {}
        }
        self.tick_preroll(events);
    }

    fn tick_loading(&mut self, item_status: ItemStatus, events: &mut Vec<PlaybackEvent>) {
        if item_status != ItemStatus::ReadyToPlay {
            return;
        }
        self.status = PlaybackStatus::Ready;
        self.position = Duration::ZERO;
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
        if self.video_enabled {
            self.preroll = Some(Preroll {
                revision: self.revision,
                deadline: Instant::now() + PREROLL_TIMEOUT,
            });
        }
    }

    fn tick_playing(
        &mut self,
        waiting: bool,
        position: Duration,
        events: &mut Vec<PlaybackEvent>,
    ) {
        let near_end = self.duration().is_some_and(|duration| {
            !duration.is_zero() && position.saturating_add(Duration::from_millis(20)) >= duration
        });
        if self.loop_restarting {
            if near_end {
                return;
            }
            self.loop_restarting = false;
        }
        self.position = position;
        let buffering_changed = waiting != self.buffering;
        self.buffering = waiting;
        if let Some(duration) = self.duration()
            && !duration.is_zero()
            && self.position.saturating_add(Duration::from_millis(20)) >= duration
        {
            if self.looping {
                self.loop_restarting = true;
                if let Some(native) = self.native.as_mut() {
                    if let Err(error) = native.loop_restart(rate_value(self.rate)) {
                        self.loop_restarting = false;
                        logging::debug!(?error, "macos playback loop restart failed");
                    }
                    native.last_frame_pts = None;
                }
                self.position = Duration::ZERO;
                events.push(PlaybackEvent::State(self.session, self.snapshot()));
            } else {
                self.status = PlaybackStatus::Ended;
                self.position = duration;
                self.buffering = false;
                events.push(PlaybackEvent::State(self.session, self.snapshot()));
            }
            self.last_state_publish = Instant::now();
            return;
        }
        if buffering_changed || self.last_state_publish.elapsed() >= STATE_PUBLISH_INTERVAL {
            self.last_state_publish = Instant::now();
            events.push(PlaybackEvent::State(self.session, self.snapshot()));
        }
    }

    fn tick_preroll(&mut self, events: &mut Vec<PlaybackEvent>) {
        if self.status == PlaybackStatus::Playing {
            self.preroll = None;
            return;
        }
        let Some(preroll) = self.preroll.take() else {
            return;
        };
        let superseded = preroll.revision != self.revision;
        let pulled = !superseded && self.pull_frame(events);
        let expired = !superseded && !pulled && Instant::now() >= preroll.deadline;
        if !superseded && !pulled && !expired {
            self.preroll = Some(preroll);
        }
    }

    fn pull_frame(&mut self, events: &mut Vec<PlaybackEvent>) -> bool {
        let Some(native) = self.native.as_mut() else {
            return false;
        };
        let Some((pts, surface)) = native.copy_frame() else {
            return false;
        };
        if native
            .last_frame_pts
            .is_some_and(|previous| pts <= previous)
        {
            return false;
        }
        native.last_frame_pts = Some(pts);
        events.push(PlaybackEvent::Frame {
            session: self.session,
            revision: self.revision,
            pts,
            pixels: VideoPixels::MacSurface(surface),
        });
        true
    }

    fn set_rate(&mut self, rate: PlaybackRate, events: &mut Vec<PlaybackEvent>) {
        self.rate = rate;
        if self.status == PlaybackStatus::Playing
            && let Some(native) = self.native.as_ref()
            && let Err(error) = native.set_rate(rate_value(rate))
        {
            logging::debug!(?error, "macos playback set_rate failed");
        }
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
    }

    fn set_volume(&mut self, volume: f32, events: &mut Vec<PlaybackEvent>) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(native) = self.native.as_ref() {
            native.set_volume(self.volume);
        }
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
    }

    fn set_muted(&mut self, muted: bool, events: &mut Vec<PlaybackEvent>) {
        self.muted = muted;
        if let Some(native) = self.native.as_ref() {
            native.set_muted(muted);
        }
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
    }

    fn set_looping(&mut self, looping: bool, events: &mut Vec<PlaybackEvent>) {
        self.looping = looping;
        events.push(PlaybackEvent::State(self.session, self.snapshot()));
    }

    fn set_video_size(&mut self, size: Option<PixelSize>) -> Result<(), PlaybackError> {
        match size {
            Some(PixelSize(0, _)) | Some(PixelSize(_, 0)) => Err(PlaybackError::InvalidRequest),
            Some(PixelSize(width, height))
                if width > MAX_VIDEO_WIDTH || height > MAX_VIDEO_HEIGHT =>
            {
                Err(PlaybackError::InvalidRequest)
            }
            Some(_) => {
                self.video_enabled = true;
                Ok(())
            }
            None => {
                self.video_enabled = false;
                self.preroll = None;
                Ok(())
            }
        }
    }

    fn open_native(mut self, request: OpenRequest) -> Self {
        let path = request.path.clone();
        let probe = local_asset(&path, false).and_then(|asset| {
            let metadata = read_metadata(asset.as_super());
            if metadata.video.is_none() && metadata.audio.is_none() {
                Err(PlaybackError::CorruptMedia)
            } else {
                Ok(metadata)
            }
        });
        match probe {
            Ok(metadata) => {
                let has_video = metadata.video.is_some();
                match open_on_main(self.session, request, self.volume, self.muted, has_video) {
                    Ok(handle) => {
                        self.metadata = Some(Arc::new(metadata));
                        self.native = Some(Native {
                            handle,
                            path,
                            frame_times: None,
                            last_frame_pts: None,
                        });
                    }
                    Err(error) => {
                        self.status = PlaybackStatus::Error;
                        self.error = Some(error);
                    }
                }
            }
            Err(error) => {
                self.status = PlaybackStatus::Error;
                self.error = Some(error);
            }
        }
        self
    }
}

fn open_on_main(
    session: SessionId,
    request: OpenRequest,
    volume: f32,
    muted: bool,
    has_video: bool,
) -> Result<MainHandle, PlaybackError> {
    run_on_main(Duration::from_secs(10), move |marker| {
        let objects = create_on_main(marker, session, &request, volume, muted, has_video)?;
        let id = NEXT_MAIN_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        MAIN_OBJECTS.with(|store| {
            store.borrow_mut().insert(id, objects);
        });
        Ok(MainHandle {
            id,
            released: false,
        })
    })?
}

fn create_on_main(
    marker: MainThreadMarker,
    session: SessionId,
    request: &OpenRequest,
    volume: f32,
    muted: bool,
    has_video: bool,
) -> Result<MainObjects, PlaybackError> {
    let path = request.path.to_str().ok_or(PlaybackError::InvalidRequest)?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
    let item =
        unsafe { AVPlayerItem::initWithAsset(marker.alloc::<AVPlayerItem>(), asset.as_super()) };
    let player = unsafe { AVPlayer::initWithPlayerItem(marker.alloc::<AVPlayer>(), Some(&item)) };
    unsafe {
        player.setAutomaticallyWaitsToMinimizeStalling(false);
        player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
        player.setVolume(volume);
        player.setMuted(muted);
    }
    let output = create_video_output();
    unsafe {
        item.addOutput(output.as_super());
    }
    LIVE_SESSIONS.fetch_add(1, Ordering::SeqCst);
    if has_video {
        LIVE_OUTPUTS.fetch_add(1, Ordering::SeqCst);
    }
    Ok(MainObjects {
        player,
        item,
        output,
        asset,
        video_output: has_video,
        session,
    })
}

fn run_on_main<R, F>(timeout: Duration, operation: F) -> Result<R, PlaybackError>
where
    R: Send + 'static,
    F: FnOnce(MainThreadMarker) -> R + Send + 'static,
{
    if let Some(marker) = MainThreadMarker::new() {
        return Ok(objc2::rc::autoreleasepool(|_| operation(marker)));
    }
    let (sender, receiver) = mpsc::channel();
    let task = RefCell::new(Some(operation));
    let block: RcBlock<dyn Fn()> = RcBlock::new(move || {
        let result = objc2::rc::autoreleasepool(|_| {
            let marker = MainThreadMarker::new();
            let operation = task.borrow_mut().take();
            match (marker, operation) {
                (Some(marker), Some(operation)) => Ok(operation(marker)),
                _ => Err(PlaybackError::BackendUnavailable),
            }
        });
        if sender.send(result).is_err() {
            logging::debug!("macos playback main dispatch dropped");
        }
    });
    schedule_on_main(&block)?;
    receiver
        .recv_timeout(timeout)
        .map_err(|_| PlaybackError::TimedOut)?
}

fn with_main_objects<R, F>(id: u64, operation: F) -> Result<R, PlaybackError>
where
    R: Send + 'static,
    F: FnOnce(&MainObjects) -> R + Send + 'static,
{
    run_on_main(MAIN_DISPATCH_TIMEOUT, move |_marker| {
        MAIN_OBJECTS.with(|store| {
            let store = store.borrow();
            let objects = store.get(&id).ok_or(PlaybackError::InvalidRequest)?;
            Ok(operation(objects))
        })
    })?
}

fn copy_buffer_at(
    objects: &MainObjects,
    item_time: CMTime,
) -> Option<(Duration, MacVideoSurface)> {
    let output = &objects.output;
    if !unsafe { output.hasNewPixelBufferForItemTime(item_time) } {
        return None;
    }
    let mut display_time = zero_time();
    let buffer = unsafe {
        output.copyPixelBufferForItemTime_itemTimeForDisplay(item_time, &mut display_time)
    }?;
    let pts = duration_from_seconds(cm_seconds(display_time))
        .or_else(|| duration_from_seconds(cm_seconds(item_time)))?;
    Some((pts, MacVideoSurface::new(buffer.into())))
}

fn schedule_on_main(block: &RcBlock<dyn Fn()>) -> Result<(), PlaybackError> {
    let run_loop = CFRunLoop::main().ok_or(PlaybackError::BackendUnavailable)?;
    let mode: CFRetained<CFType> = CFString::from_str("kCFRunLoopCommonModes").into();
    unsafe {
        run_loop.perform_block(Some(&mode), Some(block));
    }
    run_loop.wake_up();
    Ok(())
}

fn release_on_main(id: u64, wait: bool) -> Result<(), PlaybackError> {
    if MainThreadMarker::new().is_some() {
        objc2::rc::autoreleasepool(|_| {
            MAIN_OBJECTS.with(|store| {
                let released = store.borrow_mut().remove(&id);
                drop(released);
            });
        });
        return Ok(());
    }
    let (sender, receiver) = mpsc::channel();
    let block: RcBlock<dyn Fn()> = RcBlock::new(move || {
        objc2::rc::autoreleasepool(|_| {
            MAIN_OBJECTS.with(|store| {
                let released = store.borrow_mut().remove(&id);
                drop(released);
            });
        });
        if sender.send(()).is_err() {
            logging::debug!("macos playback main release dropped");
        }
    });
    schedule_on_main(&block)?;
    if wait {
        receiver
            .recv_timeout(MAIN_DISPATCH_TIMEOUT)
            .map_err(|_| PlaybackError::TimedOut)?;
    }
    Ok(())
}

fn create_video_output() -> Retained<AVPlayerItemVideoOutput> {
    let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    let surface: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    let metal = NSNumber::new_bool(true);
    let attributes = object_dictionary(&[
        ("PixelFormatType", erase_object(&format)),
        ("IOSurfaceProperties", erase_object(&surface)),
        ("MetalCompatibility", erase_object(&metal)),
    ]);
    unsafe {
        AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
            AVPlayerItemVideoOutput::alloc(),
            Some(&attributes),
        )
    }
}

enum Command {
    Open(SessionId, OpenRequest),
    Play(SessionId),
    Pause(SessionId),
    Seek {
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    },
    Step {
        session: SessionId,
        revision: u64,
        step: FrameStep,
    },
    SetRate(SessionId, PlaybackRate),
    SetVolume(SessionId, f32),
    SetMuted(SessionId, bool),
    SetLooping(SessionId, bool),
    SetVideoSize(SessionId, Option<PixelSize>),
    SeekCompleted {
        session: SessionId,
        revision: u64,
        position: Duration,
        finished: bool,
    },
    Close(SessionId),
    Shutdown,
}

struct Worker {
    live: Option<Live>,
    commands: mpsc::Sender<Command>,
}

impl Worker {
    fn handle(&mut self, command: Command, events: &mut Vec<PlaybackEvent>) {
        match command {
            Command::Open(session, request) => self.open(session, request, events),
            Command::Play(session) => self.with_live(session, events, |live, events| {
                if let Err(error) = live.play(events) {
                    events.push(PlaybackEvent::CommandFailed(session, error));
                }
            }),
            Command::Pause(session) => self.with_live(session, events, |live, events| {
                if let Err(error) = live.pause(events) {
                    events.push(PlaybackEvent::CommandFailed(session, error));
                }
            }),
            Command::Seek {
                session,
                revision,
                time,
                mode,
            } => {
                let commands = self.commands.clone();
                self.with_live(session, events, |live, events| {
                    live.seek(revision, time, mode, &commands, events);
                });
            }
            Command::Step {
                session,
                revision,
                step,
            } => {
                let commands = self.commands.clone();
                self.with_live(session, events, |live, events| {
                    live.step(revision, step, &commands, events);
                });
            }
            Command::SetRate(session, rate) => self.with_live(session, events, |live, events| {
                live.set_rate(rate, events);
            }),
            Command::SetVolume(session, volume) => {
                self.with_live(session, events, |live, events| {
                    live.set_volume(volume, events);
                });
            }
            Command::SetMuted(session, muted) => {
                self.with_live(session, events, |live, events| {
                    live.set_muted(muted, events);
                });
            }
            Command::SetLooping(session, looping) => {
                self.with_live(session, events, |live, events| {
                    live.set_looping(looping, events);
                });
            }
            Command::SetVideoSize(session, size) => {
                self.with_live(session, events, |live, events| {
                    if let Err(error) = live.set_video_size(size) {
                        events.push(PlaybackEvent::CommandFailed(session, error));
                    }
                });
            }
            Command::SeekCompleted {
                session,
                revision,
                position,
                finished,
            } => self.with_live(session, events, |live, events| {
                live.complete_seek(revision, position, finished, events);
            }),
            Command::Close(session) => self.close(session, events),
            Command::Shutdown => {}
        }
    }

    fn open(&mut self, session: SessionId, request: OpenRequest, events: &mut Vec<PlaybackEvent>) {
        if self.live.is_some() {
            events.push(PlaybackEvent::CommandFailed(session, PlaybackError::Busy));
            return;
        }
        let mut live = Live::new(session, &request);
        events.push(PlaybackEvent::State(session, live.snapshot()));
        live = live.open_native(request);
        if live.status == PlaybackStatus::Error {
            events.push(PlaybackEvent::State(session, live.snapshot()));
        }
        self.live = Some(live);
    }

    fn close(&mut self, session: SessionId, events: &mut Vec<PlaybackEvent>) {
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.session == session)
        {
            if let Some(mut live) = self.live.take()
                && let Some(mut native) = live.native.take()
                && let Err(error) = native.handle.release(true)
            {
                logging::debug!(?error, "macos playback release failed");
            }
            events.push(PlaybackEvent::Closed(session));
        }
    }

    fn with_live(
        &mut self,
        session: SessionId,
        events: &mut Vec<PlaybackEvent>,
        operation: impl FnOnce(&mut Live, &mut Vec<PlaybackEvent>),
    ) {
        if let Some(live) = self.live.as_mut().filter(|live| live.session == session) {
            operation(live, events);
        } else {
            events.push(PlaybackEvent::CommandFailed(
                session,
                PlaybackError::InvalidRequest,
            ));
        }
    }

    fn tick(&mut self, events: &mut Vec<PlaybackEvent>) {
        if let Some(live) = self.live.as_mut() {
            live.tick(events);
        }
    }

    fn timeout(&self) -> Duration {
        match self.live.as_ref() {
            Some(live)
                if matches!(
                    live.status,
                    PlaybackStatus::Loading | PlaybackStatus::Playing
                ) =>
            {
                MAIN_LOOP_ACTIVE
            }
            Some(live) if live.preroll.is_some() => MAIN_LOOP_ACTIVE,
            Some(_) => MAIN_LOOP_IDLE,
            None => MAIN_LOOP_IDLE,
        }
    }
}

struct ExtractionJob {
    id: ExtractionId,
    path: PathBuf,
    request: ExtractionRequest,
}

#[derive(Default)]
struct ExtractionState {
    pending: VecDeque<ExtractionJob>,
    running: Option<ExtractionId>,
    cancel: Option<Arc<AtomicBool>>,
    shutdown: bool,
}

struct Extraction {
    state: Mutex<ExtractionState>,
    signal: Condvar,
    sink: PlaybackEventSink,
}

impl Extraction {
    fn lock(&self) -> MutexGuard<'_, ExtractionState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn submit(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        if !valid_extraction_request(&request) {
            return Err(PlaybackError::InvalidRequest);
        }
        let mut state = self.lock();
        if state.shutdown {
            return Err(PlaybackError::BackendUnavailable);
        }
        if state.running == Some(id) || state.pending.iter().any(|job| job.id == id) {
            return Err(PlaybackError::InvalidRequest);
        }
        let capacity = if state.running.is_some() {
            MAX_EXTRACTION_WAITING
        } else {
            MAX_EXTRACTION_WAITING + 1
        };
        if state.pending.len() >= capacity {
            return Err(PlaybackError::Busy);
        }
        state.pending.push_back(ExtractionJob { id, path, request });
        self.signal.notify_one();
        Ok(())
    }

    fn cancel(&self, id: ExtractionId) {
        let mut cancelled = None;
        {
            let mut state = self.lock();
            if state.running == Some(id) {
                if let Some(flag) = &state.cancel {
                    flag.store(true, Ordering::SeqCst);
                }
                return;
            }
            if let Some(index) = state.pending.iter().position(|job| job.id == id) {
                state.pending.remove(index);
                cancelled = Some(id);
            }
        }
        if let Some(id) = cancelled {
            (self.sink)(PlaybackEvent::Extracted(id, Err(PlaybackError::Cancelled)));
        }
    }
}

pub struct MacPlaybackBackend {
    commands: Mutex<mpsc::Sender<Command>>,
    extraction: Arc<Extraction>,
}

impl MacPlaybackBackend {
    fn send(&self, command: Command) -> Result<(), PlaybackError> {
        let sender = self
            .commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sender
            .send(command)
            .map_err(|_| PlaybackError::BackendUnavailable)
    }
}

impl PlaybackBackend for MacPlaybackBackend {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError> {
        self.send(Command::Open(session, request))
    }

    fn play(&self, session: SessionId) -> Result<(), PlaybackError> {
        self.send(Command::Play(session))
    }

    fn pause(&self, session: SessionId) -> Result<(), PlaybackError> {
        self.send(Command::Pause(session))
    }

    fn seek(
        &self,
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    ) -> Result<(), PlaybackError> {
        self.send(Command::Seek {
            session,
            revision,
            time,
            mode,
        })
    }

    fn step(
        &self,
        session: SessionId,
        revision: u64,
        step: FrameStep,
    ) -> Result<(), PlaybackError> {
        self.send(Command::Step {
            session,
            revision,
            step,
        })
    }

    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError> {
        self.send(Command::SetRate(session, rate))
    }

    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError> {
        if !volume.is_finite() {
            return Err(PlaybackError::InvalidRequest);
        }
        self.send(Command::SetVolume(session, volume))
    }

    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError> {
        self.send(Command::SetMuted(session, muted))
    }

    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError> {
        self.send(Command::SetLooping(session, looping))
    }

    fn set_video_size(
        &self,
        session: SessionId,
        size: Option<PixelSize>,
    ) -> Result<(), PlaybackError> {
        self.send(Command::SetVideoSize(session, size))
    }

    fn close(&self, session: SessionId) {
        if let Err(error) = self.send(Command::Close(session)) {
            logging::debug!(?error, "macos playback close not delivered");
        }
    }

    fn extract(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        self.extraction.submit(id, path, request)
    }

    fn cancel_extraction(&self, id: ExtractionId) {
        self.extraction.cancel(id);
    }

    fn pulls_display_frames(&self) -> bool {
        true
    }

    fn pull_display_frame(&self, session: SessionId) -> Option<(Duration, VideoPixels)> {
        if MainThreadMarker::new().is_none() {
            return None;
        }
        objc2::rc::autoreleasepool(|_| {
            MAIN_OBJECTS.with(|store| {
                let store = store.borrow();
                let objects = store
                    .values()
                    .find(|objects| objects.session == session && objects.video_output)?;
                let host_seconds = CVGetCurrentHostTime() as f64 / CVGetHostClockFrequency();
                let item_time = unsafe { objects.output.itemTimeForHostTime(host_seconds) };
                copy_buffer_at(objects, item_time)
                    .map(|(pts, surface)| (pts, VideoPixels::MacSurface(surface)))
            })
        })
    }
}

impl Drop for MacPlaybackBackend {
    fn drop(&mut self) {
        if let Err(error) = self.send(Command::Shutdown) {
            logging::debug!(?error, "macos playback shutdown not delivered");
        }
        self.extraction.lock().shutdown = true;
        self.extraction.signal.notify_all();
    }
}

pub(super) fn backend(sink: PlaybackEventSink) -> Result<Arc<dyn PlaybackBackend>, PlaybackError> {
    let (sender, receiver) = mpsc::channel();
    let worker_sender = sender.clone();
    let worker_sink = sink.clone();
    thread::Builder::new()
        .name("openflow-media-macos-playback".to_owned())
        .spawn(move || playback_loop(receiver, worker_sender, worker_sink))
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    let extraction = Arc::new(Extraction {
        state: Mutex::new(ExtractionState::default()),
        signal: Condvar::new(),
        sink: sink.clone(),
    });
    let worker_extraction = extraction.clone();
    if thread::Builder::new()
        .name("openflow-media-macos-extraction".to_owned())
        .spawn(move || extraction_loop(worker_extraction))
        .is_err()
    {
        if sender.send(Command::Shutdown).is_err() {
            logging::debug!("macos playback shutdown not delivered after extraction spawn failure");
        }
        return Err(PlaybackError::BackendUnavailable);
    }
    Ok(Arc::new(MacPlaybackBackend {
        commands: Mutex::new(sender),
        extraction,
    }))
}

pub(super) fn facts_backend() -> Result<Arc<dyn MediaFactsBackend>, PlaybackError> {
    Ok(Arc::new(MacFactsBackend))
}

struct MacFactsBackend;

impl MediaFactsBackend for MacFactsBackend {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError> {
        objc2::rc::autoreleasepool(|_| read_facts(request, cancel))
    }

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError> {
        objc2::rc::autoreleasepool(|_| extract_requested_frame(request, cancel))
    }
}

fn read_facts(
    request: &MediaFactRequest,
    cancel: &CancellationToken,
) -> Result<MediaFacts, PlaybackError> {
    if cancel.is_cancelled() {
        return Err(PlaybackError::Cancelled);
    }
    let mime_type = mime_type_for_path(request.path());
    let hinted_media_type = mime_type.and_then(media_type_for_mime);
    let size_bytes = std::fs::metadata(request.path())
        .map_err(|error| local_media_error(error.kind()))?
        .len();
    let asset = local_asset(request.path(), hinted_media_type == Some(MediaType::Image))?;
    let metadata = read_metadata(asset.as_super());
    let video = video_track(asset.as_super());
    let audio = audio_track(asset.as_super());
    let is_image = match hinted_media_type {
        Some(MediaType::Image) => video
            .as_ref()
            .is_none_or(|track| (unsafe { track.nominalFrameRate() }) <= 0.0),
        Some(MediaType::Video) | Some(MediaType::Audio) | None => {
            video.as_ref().is_some_and(|track| {
                (unsafe { track.nominalFrameRate() }) <= 0.0
                    && metadata.duration.is_none_or(|duration| duration.is_zero())
            })
        }
    };
    let media_type = match (is_image, video.is_some(), audio.is_some()) {
        (true, ..) => Some(MediaType::Image),
        (false, true, _) => Some(MediaType::Video),
        (false, false, true) => Some(MediaType::Audio),
        (false, false, false) => None,
    };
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
    if let Some(video) = video.as_ref() {
        facts = facts.with_dimensions(oriented_size(video));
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
        let times = frame_times(asset.as_super(), Some(cancel))?;
        let times = trim_frame_times_to_display(times, duration);
        let schedule = FrameSchedule::from_presentation_times(times, duration)
            .map_err(|_| PlaybackError::CorruptMedia)?;
        facts = facts.with_frame_schedule(schedule);
    }
    if cancel.is_cancelled() {
        return Err(PlaybackError::Cancelled);
    }
    Ok(facts)
}

fn extract_requested_frame(
    request: &FrameExtractionRequest,
    cancel: &CancellationToken,
) -> Result<ExtractedFrame, PlaybackError> {
    if cancel.is_cancelled() {
        return Err(PlaybackError::Cancelled);
    }
    let asset = local_asset(request.path(), false)?;
    let generator = image_generator(asset.as_super(), request.max_size())?;
    if cancel.is_cancelled() {
        return Err(PlaybackError::Cancelled);
    }
    let (media_time, frame) = generate_image(&generator, request.media_time(), request.max_size())?;
    let presentation_time = media_time.saturating_sub(request.timeline_origin());
    Ok(ExtractedFrame::new(presentation_time, media_time, frame))
}

fn local_media_error(kind: std::io::ErrorKind) -> PlaybackError {
    match kind {
        std::io::ErrorKind::NotFound => PlaybackError::FileMissing,
        std::io::ErrorKind::PermissionDenied => PlaybackError::PermissionDenied,
        std::io::ErrorKind::InvalidInput => PlaybackError::InvalidRequest,
        std::io::ErrorKind::TimedOut => PlaybackError::TimedOut,
        _ => PlaybackError::CorruptMedia,
    }
}

fn local_asset(path: &Path, allow_unplayable: bool) -> Result<Retained<AVURLAsset>, PlaybackError> {
    let metadata = std::fs::metadata(path).map_err(|error| local_media_error(error.kind()))?;
    if !metadata.is_file() {
        return Err(PlaybackError::FileMissing);
    }
    let path = path.to_str().ok_or(PlaybackError::InvalidRequest)?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
    if !allow_unplayable && !unsafe { asset.isPlayable() } {
        return Err(PlaybackError::UnsupportedCodec);
    }
    Ok(asset)
}

fn playback_loop(
    receiver: mpsc::Receiver<Command>,
    commands: mpsc::Sender<Command>,
    sink: PlaybackEventSink,
) {
    let mut worker = Worker {
        live: None,
        commands,
    };
    loop {
        let timeout = worker.timeout();
        match receiver.recv_timeout(timeout) {
            Ok(command) => {
                let mut batch = Vec::new();
                batch.push(command);
                while batch.len() < MAX_COMMAND_BATCH {
                    match receiver.try_recv() {
                        Ok(command) => batch.push(command),
                        Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
                    }
                }
                let mut events = Vec::new();
                let mut shutdown = false;
                for command in coalesce_commands(batch) {
                    if matches!(command, Command::Shutdown) {
                        shutdown = true;
                        continue;
                    }
                    objc2::rc::autoreleasepool(|_| worker.handle(command, &mut events));
                }
                emit(&sink, events);
                if shutdown {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let mut events = Vec::new();
                objc2::rc::autoreleasepool(|_| worker.tick(&mut events));
                emit(&sink, events);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(mut live) = worker.live.take()
        && let Some(mut native) = live.native.take()
        && let Err(error) = native.handle.release(false)
    {
        logging::debug!(?error, "macos playback shutdown release failed");
    }
}

fn extraction_loop(extraction: Arc<Extraction>) {
    loop {
        let job = {
            let mut state = extraction.lock();
            loop {
                if state.shutdown && state.pending.is_empty() {
                    return;
                }
                if let Some(job) = state.pending.pop_front() {
                    break job;
                }
                state = extraction
                    .signal
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut state = extraction.lock();
            state.running = Some(job.id);
            state.cancel = Some(cancel.clone());
        }
        let result = objc2::rc::autoreleasepool(|_| run_extraction(&job, &cancel));
        {
            let mut state = extraction.lock();
            state.running = None;
            state.cancel = None;
        }
        let result = if cancel.load(Ordering::SeqCst) {
            Err(PlaybackError::Cancelled)
        } else {
            result
        };
        (extraction.sink)(PlaybackEvent::Extracted(job.id, result));
    }
}

fn emit(sink: &PlaybackEventSink, events: Vec<PlaybackEvent>) {
    for event in events {
        sink(event);
    }
}

fn coalesce_commands(commands: Vec<Command>) -> Vec<Command> {
    let mut position = false;
    let mut rate = false;
    let mut volume = false;
    let mut muted = false;
    let mut video_size = false;
    let mut newest_revision = None;
    let mut kept = Vec::with_capacity(commands.len());
    for command in commands.into_iter().rev() {
        let stale_completion = match &command {
            Command::SeekCompleted { revision, .. } => {
                newest_revision.is_some_and(|newest| *revision < newest)
            }
            Command::Open(..)
            | Command::Play(..)
            | Command::Pause(..)
            | Command::Seek { .. }
            | Command::Step { .. }
            | Command::SetRate(..)
            | Command::SetVolume(..)
            | Command::SetMuted(..)
            | Command::SetLooping(..)
            | Command::SetVideoSize(..)
            | Command::Close(..)
            | Command::Shutdown => false,
        };
        let superseded = match command {
            Command::Seek { revision, .. } | Command::Step { revision, .. } => {
                newest_revision =
                    Some(newest_revision.map_or(revision, |current| current.max(revision)));
                std::mem::replace(&mut position, true)
            }
            Command::SetRate(..) => std::mem::replace(&mut rate, true),
            Command::SetVolume(..) => std::mem::replace(&mut volume, true),
            Command::SetMuted(..) => std::mem::replace(&mut muted, true),
            Command::SetVideoSize(..) => std::mem::replace(&mut video_size, true),
            Command::Open(..)
            | Command::Play(..)
            | Command::Pause(..)
            | Command::SeekCompleted { .. }
            | Command::SetLooping(..)
            | Command::Close(..)
            | Command::Shutdown => false,
        };
        if !superseded && !stale_completion {
            kept.push(command);
        }
    }
    kept.reverse();
    kept
}

fn rate_value(rate: PlaybackRate) -> f32 {
    match rate {
        PlaybackRate::Half => 0.5,
        PlaybackRate::Normal => 1.0,
        PlaybackRate::OneAndHalf => 1.5,
        PlaybackRate::Double => 2.0,
    }
}

fn zero_time() -> CMTime {
    unsafe { CMTime::new(0, 600) }
}

fn cm_time(time: Duration) -> CMTime {
    const ROUNDING_MARGIN: Duration = Duration::from_micros(1);
    let seconds = time.saturating_add(ROUNDING_MARGIN).as_secs_f64();
    unsafe { CMTime::with_seconds(seconds, 1_000_000_000) }
}

fn cm_seconds(time: CMTime) -> f64 {
    unsafe { time.seconds() }
}

fn duration_from_seconds(seconds: f64) -> Option<Duration> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    Duration::try_from_secs_f64(seconds).ok()
}

fn clamp_duration(time: Duration, duration: Option<Duration>) -> Duration {
    match duration {
        Some(duration) => time.min(duration),
        None => time,
    }
}

fn adjacent_frame(times: &[Duration], current: Duration, step: FrameStep) -> Option<Duration> {
    const EPSILON: Duration = Duration::from_millis(1);
    match step {
        FrameStep::Next => times
            .iter()
            .copied()
            .find(|time| *time > current.saturating_add(EPSILON))
            .or_else(|| times.last().copied()),
        FrameStep::Previous => times
            .iter()
            .copied()
            .rev()
            .find(|time| *time < current.saturating_sub(EPSILON))
            .or_else(|| times.first().copied()),
    }
}

fn seek_handler(
    commands: mpsc::Sender<Command>,
    session: SessionId,
    revision: u64,
    position: Duration,
) -> RcBlock<dyn Fn(Bool)> {
    RcBlock::new(move |finished: Bool| {
        if commands
            .send(Command::SeekCompleted {
                session,
                revision,
                position,
                finished: finished.as_bool(),
            })
            .is_err()
        {
            logging::debug!("macos playback seek completion dropped");
        }
    })
}

fn object_dictionary(
    entries: &[(&str, &AnyObject)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<Retained<NSString>> = entries
        .iter()
        .map(|(key, _)| NSString::from_str(key))
        .collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let objects: Vec<&AnyObject> = entries.iter().map(|(_, object)| *object).collect();
    NSDictionary::from_slices(&key_refs, &objects)
}

fn erase_object<T: Message>(object: &Retained<T>) -> &AnyObject {
    unsafe { &*(Retained::as_ptr(object) as *const AnyObject) }
}

fn read_metadata(asset: &AVAsset) -> PlaybackMetadata {
    let duration = duration_from_seconds(cm_seconds(unsafe { asset.duration() }));
    let video = video_track(asset).map(|track| VideoMetadata {
        size: Some(oriented_size(&track)),
        frame_rate: frame_rate(&track),
        codec: codec_name(&track),
    });
    let audio = audio_track(asset).map(|track| audio_metadata(&track));
    PlaybackMetadata {
        duration,
        video,
        audio,
    }
}

#[expect(
    deprecated,
    reason = "synchronous track access stays available for local files"
)]
fn video_track(asset: &AVAsset) -> Option<Retained<AVAssetTrack>> {
    let media_type = NSString::from_str("vide");
    let tracks = unsafe { asset.tracksWithMediaType(&media_type) };
    tracks.iter().next()
}

#[expect(
    deprecated,
    reason = "synchronous track access stays available for local files"
)]
fn audio_track(asset: &AVAsset) -> Option<Retained<AVAssetTrack>> {
    let media_type = NSString::from_str("soun");
    let tracks = unsafe { asset.tracksWithMediaType(&media_type) };
    tracks.iter().next()
}

fn oriented_size(track: &AVAssetTrack) -> PixelSize {
    let size = unsafe { track.naturalSize() };
    let transform = unsafe { track.preferredTransform() };
    let width = (transform.a * size.width + transform.c * size.height).abs();
    let height = (transform.b * size.width + transform.d * size.height).abs();
    PixelSize(width.round() as u32, height.round() as u32)
}

fn frame_rate(track: &AVAssetTrack) -> Option<f64> {
    let rate = unsafe { track.nominalFrameRate() };
    if rate.is_finite() && rate > 0.0 {
        Some(rate as f64)
    } else {
        None
    }
}

fn codec_name(track: &AVAssetTrack) -> Option<String> {
    let description = format_description(track)?;
    let subtype = unsafe { description.media_sub_type() };
    let bytes = subtype.to_be_bytes();
    let name = String::from_utf8_lossy(&bytes).trim().to_owned();
    Some(match name.as_str() {
        "avc1" | "avc3" => "h264".to_owned(),
        "hvc1" | "hev1" => "hevc".to_owned(),
        other => other.to_owned(),
    })
}

fn audio_metadata(track: &AVAssetTrack) -> AudioMetadata {
    let mut metadata = AudioMetadata {
        sample_rate: None,
        channels: None,
        codec: codec_name(track),
    };
    let Some(description) = format_description(track) else {
        return metadata;
    };
    let basic = unsafe {
        objc2_core_media::CMAudioFormatDescriptionGetStreamBasicDescription(&description)
    };
    if !basic.is_null() {
        let basic = unsafe { &*basic };
        metadata.sample_rate = Some(basic.mSampleRate as u32);
        metadata.channels = Some(basic.mChannelsPerFrame as u16);
    }
    metadata
}

fn format_description(track: &AVAssetTrack) -> Option<CFRetained<CMFormatDescription>> {
    let descriptions = unsafe { track.formatDescriptions() };
    let object = descriptions.iter().next()?;
    let pointer = Retained::as_ptr(&object) as *mut CMFormatDescription;
    let pointer = NonNull::new(pointer)?;
    Some(unsafe { CFRetained::retain(pointer) })
}

fn frame_times(
    asset: &AVAsset,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<Duration>, PlaybackError> {
    let Some(track) = video_track(asset) else {
        return Ok(Vec::new());
    };
    let reader = unsafe { AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset) }
        .map_err(|_| PlaybackError::CorruptMedia)?;
    let output = unsafe {
        AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            &track,
            None,
        )
    };
    unsafe {
        reader.addOutput(output.as_super());
    }
    if !unsafe { reader.startReading() } {
        return Err(PlaybackError::CorruptMedia);
    }
    let mut times = Vec::new();
    while let Some(sample) = unsafe { output.copyNextSampleBuffer() } {
        if let Some(cancel) = cancel
            && cancel.is_cancelled()
        {
            unsafe {
                reader.cancelReading();
            }
            return Err(PlaybackError::Cancelled);
        }
        let time = unsafe { sample.output_presentation_time_stamp() };
        if is_displayed(&sample)
            && let Some(time) = duration_from_seconds(cm_seconds(time))
        {
            times.push(time);
        }
    }
    times.sort_unstable();
    times.dedup();
    let status = unsafe { reader.status() };
    if status == AVAssetReaderStatus::Failed {
        return Err(PlaybackError::CorruptMedia);
    }
    if status == AVAssetReaderStatus::Cancelled {
        return Err(PlaybackError::Cancelled);
    }
    if status != AVAssetReaderStatus::Completed {
        return Err(PlaybackError::Interrupted);
    }
    Ok(times)
}

fn is_displayed(sample: &CMSampleBuffer) -> bool {
    let is_hidden = unsafe { sample.sample_attachments_array(false) }
        .map(|attachments| unsafe {
            CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(attachments)
        })
        .and_then(|attachments| attachments.get(0))
        .and_then(|attachments| attachments.get(unsafe { kCMSampleAttachmentKey_DoNotDisplay }))
        .is_some_and(|hidden| hidden.downcast_ref() == Some(CFBoolean::new(true)));
    !is_hidden && unsafe { sample.num_samples() } > 0
}

fn read_frame_times(asset: &AVAsset) -> Vec<Duration> {
    match frame_times(asset, None) {
        Ok(times) => times,
        Err(error) => {
            logging::debug!(?error, "macos playback frame time scan failed");
            Vec::new()
        }
    }
}

fn run_extraction(
    job: &ExtractionJob,
    cancel: &AtomicBool,
) -> Result<ExtractionResult, PlaybackError> {
    let metadata = std::fs::metadata(&job.path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => PlaybackError::FileMissing,
        std::io::ErrorKind::PermissionDenied => PlaybackError::PermissionDenied,
        _ => PlaybackError::CorruptMedia,
    })?;
    if !metadata.is_file() {
        return Err(PlaybackError::FileMissing);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(PlaybackError::Cancelled);
    }
    let path = job.path.to_str().ok_or(PlaybackError::InvalidRequest)?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
    if !unsafe { asset.isPlayable() } {
        return Err(PlaybackError::UnsupportedCodec);
    }
    let metadata = read_metadata(asset.as_super());
    match &job.request {
        ExtractionRequest::Metadata => Ok(ExtractionResult::Metadata(metadata)),
        ExtractionRequest::Poster { max_size } => {
            let (time, frame) = extract_poster(asset.as_super(), &metadata, *max_size, cancel)?;
            Ok(ExtractionResult::Poster(time, frame))
        }
        ExtractionRequest::ScrubFrames { count, max_size } => {
            let frames = extract_scrub(asset.as_super(), &metadata, *count, *max_size, cancel)?;
            Ok(ExtractionResult::ScrubFrames(frames))
        }
        ExtractionRequest::Waveform { bins } => {
            let peaks = extract_waveform(asset.as_super(), *bins, &metadata, cancel)?;
            Ok(ExtractionResult::Waveform(Arc::from(peaks)))
        }
    }
}

fn image_generator(
    asset: &AVAsset,
    max_size: PixelSize,
) -> Result<Retained<AVAssetImageGenerator>, PlaybackError> {
    let generator =
        unsafe { AVAssetImageGenerator::initWithAsset(AVAssetImageGenerator::alloc(), asset) };
    unsafe {
        generator.setAppliesPreferredTrackTransform(true);
        generator.setMaximumSize(CGSize::new(max_size.0 as f64, max_size.1 as f64));
        generator.setRequestedTimeToleranceBefore(zero_time());
        generator.setRequestedTimeToleranceAfter(zero_time());
    }
    Ok(generator)
}

fn extract_poster(
    asset: &AVAsset,
    metadata: &PlaybackMetadata,
    max_size: PixelSize,
    cancel: &AtomicBool,
) -> Result<(Duration, BgraFrame), PlaybackError> {
    let duration = metadata.duration.unwrap_or(Duration::ZERO);
    let first = Duration::from_secs(1).min(duration / 10);
    let second = Duration::from_secs(1).max(duration / 10);
    let second = second.min(duration.saturating_sub(Duration::from_millis(1)));
    let generator = image_generator(asset, max_size)?;
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    if cancel.load(Ordering::SeqCst) {
        return Err(PlaybackError::Cancelled);
    }
    let first_image = generate_image(&generator, first, max_size);
    if Instant::now() >= deadline {
        return Err(PlaybackError::TimedOut);
    }
    match first_image {
        Ok((time, frame)) => {
            if !is_black(&frame) || second <= first {
                return Ok((time, frame));
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(PlaybackError::Cancelled);
            }
            let later = generate_image(&generator, second, max_size);
            if Instant::now() >= deadline {
                return Err(PlaybackError::TimedOut);
            }
            if let Ok((later_time, later)) = later
                && !is_black(&later)
            {
                return Ok((later_time, later));
            }
            Ok((time, frame))
        }
        Err(_) => {
            if cancel.load(Ordering::SeqCst) {
                return Err(PlaybackError::Cancelled);
            }
            let fallback = generate_image(&generator, second, max_size);
            if Instant::now() >= deadline {
                return Err(PlaybackError::TimedOut);
            }
            fallback
        }
    }
}

fn extract_scrub(
    asset: &AVAsset,
    metadata: &PlaybackMetadata,
    count: u16,
    max_size: PixelSize,
    cancel: &AtomicBool,
) -> Result<Vec<(Duration, BgraFrame)>, PlaybackError> {
    let duration = metadata.duration.unwrap_or(Duration::ZERO);
    let generator = image_generator(asset, max_size)?;
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    let mut frames = Vec::new();
    for index in 0..count {
        if cancel.load(Ordering::SeqCst) {
            return Err(PlaybackError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(PlaybackError::TimedOut);
        }
        let fraction = (2 * index as u64 + 1) as f64 / (2.0 * f64::from(count));
        let time = Duration::try_from_secs_f64(duration.as_secs_f64() * fraction)
            .unwrap_or(Duration::ZERO);
        if let Ok(frame) = generate_image(&generator, time, max_size) {
            frames.push(frame);
        }
        if Instant::now() >= deadline {
            return Err(PlaybackError::TimedOut);
        }
    }
    Ok(frames)
}

#[expect(
    deprecated,
    reason = "synchronous image generation is acceptable on the extraction worker"
)]
fn generate_image(
    generator: &AVAssetImageGenerator,
    time: Duration,
    max_size: PixelSize,
) -> Result<(Duration, BgraFrame), PlaybackError> {
    let mut actual = zero_time();
    let image = unsafe { generator.copyCGImageAtTime_actualTime_error(cm_time(time), &mut actual) }
        .map_err(|_| PlaybackError::CorruptMedia)?;
    let bytes = bgra_from_image(&image, max_size).ok_or(PlaybackError::CorruptMedia)?;
    let actual = duration_from_seconds(cm_seconds(actual)).unwrap_or(time);
    Ok((actual, bytes))
}

fn bgra_from_image(image: &CGImage, max_size: PixelSize) -> Option<BgraFrame> {
    let source_width = CGImage::width(Some(image));
    let source_height = CGImage::height(Some(image));
    if source_width == 0 || source_height == 0 {
        return None;
    }
    let scale = (max_size.0 as f64 / source_width as f64)
        .min(max_size.1 as f64 / source_height as f64)
        .min(1.0);
    let width = ((source_width as f64 * scale).round() as usize).max(1);
    let height = ((source_height as f64 * scale).round() as usize).max(1);
    let mut bytes = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];
    let color_space = CGColorSpace::new_device_rgb()?;
    let unconverted = CGImage::color_space(Some(image))
        .filter(|space| !space.is_wide_gamut_rgb())
        .and_then(|_| CGImage::new_copy_with_color_space(Some(image), Some(&color_space)));
    let bitmap_info =
        CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let context = unsafe {
        CGBitmapContextCreateWithData(
            bytes.as_mut_ptr().cast(),
            width,
            height,
            8,
            width.checked_mul(4)?,
            Some(&color_space),
            bitmap_info,
            None,
            std::ptr::null_mut(),
        )
    }?;
    CGContext::draw_image(
        Some(&context),
        CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64)),
        Some(unconverted.as_deref().unwrap_or(image)),
    );
    drop(context);
    for pixel in bytes.chunks_mut(4) {
        pixel[3] = 255;
    }
    BgraFrame::new(PixelSize(width as u32, height as u32), bytes).ok()
}

fn is_black(frame: &BgraFrame) -> bool {
    let PixelSize(width, height) = frame.size;
    let bytes = &frame.bytes;
    let mut black = 0usize;
    let mut sampled = 0usize;
    let stride = ((width as usize * height as usize) / 4096).max(1);
    for index in (0..width as usize * height as usize).step_by(stride) {
        let offset = index * 4;
        let Some(pixel) = bytes.get(offset..offset + 4) else {
            continue;
        };
        let luma = (pixel[0] as u32 * 114 + pixel[1] as u32 * 587 + pixel[2] as u32 * 299) / 1000;
        sampled += 1;
        if luma <= BLACK_LUMA_LIMIT {
            black += 1;
        }
    }
    sampled > 0 && black * 100 >= sampled * 98
}

fn extract_waveform(
    asset: &AVAsset,
    bins: u16,
    metadata: &PlaybackMetadata,
    cancel: &AtomicBool,
) -> Result<Vec<f32>, PlaybackError> {
    if bins == 0 {
        return Ok(Vec::new());
    }
    let Some(track) = audio_track(asset) else {
        return Ok(vec![0.0; bins as usize * 2]);
    };
    let Ok(reader) = (unsafe { AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset) })
    else {
        return Err(PlaybackError::CorruptMedia);
    };
    let sample_rate = metadata
        .audio
        .as_ref()
        .and_then(|audio| audio.sample_rate)
        .filter(|&rate| rate > 0)
        .unwrap_or(48_000);
    let channels = metadata
        .audio
        .as_ref()
        .and_then(|audio| audio.channels)
        .unwrap_or(2)
        .max(1);
    let settings = object_dictionary(&[
        (
            "AVFormatIDKey",
            erase_object(&NSNumber::new_u32(LINEAR_PCM_FORMAT)),
        ),
        (
            "AVSampleRateKey",
            erase_object(&NSNumber::new_f64(sample_rate as f64)),
        ),
        (
            "AVNumberOfChannelsKey",
            erase_object(&NSNumber::new_u32(channels as u32)),
        ),
        (
            "AVLinearPCMBitDepthKey",
            erase_object(&NSNumber::new_u32(16)),
        ),
        (
            "AVLinearPCMIsFloatKey",
            erase_object(&NSNumber::new_bool(false)),
        ),
        (
            "AVLinearPCMIsBigEndianKey",
            erase_object(&NSNumber::new_bool(false)),
        ),
        (
            "AVLinearPCMIsNonInterleaved",
            erase_object(&NSNumber::new_bool(false)),
        ),
    ]);
    let output = unsafe {
        AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            &track,
            Some(&settings),
        )
    };
    unsafe {
        reader.addOutput(output.as_super());
    }
    if !unsafe { reader.startReading() } {
        return Err(PlaybackError::CorruptMedia);
    }
    let total_frames = metadata
        .duration
        .map(|duration| (duration.as_secs_f64() * sample_rate as f64) as u64)
        .unwrap_or(0)
        .max(1);
    let deadline = Instant::now() + EXTRACTION_TIMEOUT;
    let mut minimum = vec![0.0f32; bins as usize];
    let mut maximum = vec![0.0f32; bins as usize];
    let mut frame_index = 0u64;
    while let Some(sample) = unsafe { output.copyNextSampleBuffer() } {
        if cancel.load(Ordering::SeqCst) {
            unsafe {
                reader.cancelReading();
            }
            return Err(PlaybackError::Cancelled);
        }
        if Instant::now() >= deadline {
            unsafe {
                reader.cancelReading();
            }
            return Err(PlaybackError::TimedOut);
        }
        let Some(data) = (unsafe { sample.data_buffer() }) else {
            continue;
        };
        let length = unsafe { data.data_length() };
        let mut bytes = vec![0u8; length];
        let Some(destination) = NonNull::new(bytes.as_mut_ptr().cast()) else {
            continue;
        };
        if unsafe { data.copy_data_bytes(0, length, destination) } != 0 {
            continue;
        }
        for frame in bytes.chunks_exact(2 * channels as usize) {
            let mut low = 0i16;
            let mut high = 0i16;
            for channel in 0..channels as usize {
                let offset = channel * 2;
                let sample = i16::from_le_bytes([frame[offset], frame[offset + 1]]);
                low = low.min(sample);
                high = high.max(sample);
            }
            let bin = (frame_index.saturating_mul(bins as u64) / total_frames).min(bins as u64 - 1)
                as usize;
            minimum[bin] = minimum[bin].min((low as f32 / i16::MAX as f32).clamp(-1.0, 1.0));
            maximum[bin] = maximum[bin].max((high as f32 / i16::MAX as f32).clamp(-1.0, 1.0));
            frame_index += 1;
        }
    }
    match unsafe { reader.status() } {
        AVAssetReaderStatus::Completed => {}
        AVAssetReaderStatus::Cancelled => return Err(PlaybackError::Cancelled),
        _ => return Err(PlaybackError::CorruptMedia),
    }
    let mut peaks = vec![0.0f32; bins as usize * 2];
    for bin in 0..bins as usize {
        peaks[bin * 2] = minimum[bin];
        peaks[bin * 2 + 1] = maximum[bin];
    }
    Ok(peaks)
}

#[cfg(test)]
mod coalescing_tests {
    use super::*;

    fn seek(revision: u64) -> Command {
        Command::Seek {
            session: SessionId(1),
            revision,
            time: Duration::from_secs(1),
            mode: SeekMode::Accurate,
        }
    }

    fn completion(revision: u64) -> Command {
        Command::SeekCompleted {
            session: SessionId(1),
            revision,
            position: Duration::from_secs(1),
            finished: true,
        }
    }

    #[test]
    fn drops_a_completion_superseded_by_a_newer_seek() {
        let commands = coalesce_commands(vec![completion(1), seek(2)]);
        assert_eq!(commands.len(), 1);
        assert!(matches!(
            commands.first(),
            Some(Command::Seek { revision: 2, .. })
        ));
    }

    #[test]
    fn keeps_a_completion_for_the_newest_seek() {
        let commands = coalesce_commands(vec![seek(2), completion(2)]);
        assert_eq!(commands.len(), 2);
        assert!(matches!(
            commands.first(),
            Some(Command::Seek { revision: 2, .. })
        ));
        assert!(matches!(
            commands.get(1),
            Some(Command::SeekCompleted { revision: 2, .. })
        ));
    }
}
