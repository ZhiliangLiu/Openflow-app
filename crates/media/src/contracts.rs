use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use types::CancellationToken;

use crate::playback::{BgraFrame, MAX_EXTRACTION_FRAME, PixelSize, PlaybackError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactRequirements {
    frame_schedule: bool,
}

impl FactRequirements {
    pub const fn new() -> Self {
        Self {
            frame_schedule: false,
        }
    }

    pub const fn with_frame_schedule(self) -> Self {
        Self {
            frame_schedule: true,
        }
    }

    pub const fn frame_schedule(self) -> bool {
        self.frame_schedule
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MediaType {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MediaFacts {
    mime_type: Option<String>,
    media_type: Option<MediaType>,
    size_bytes: Option<u64>,
    duration: Option<Duration>,
    dimensions: Option<PixelSize>,
    frame_rate: Option<f64>,
    frame_schedule: Option<FrameSchedule>,
    audio: Option<AudioFacts>,
}

impl MediaFacts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    pub fn with_media_type(mut self, media_type: MediaType) -> Self {
        self.media_type = Some(media_type);
        self
    }

    pub fn with_size_bytes(mut self, size_bytes: u64) -> Self {
        self.size_bytes = Some(size_bytes);
        self
    }

    pub fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    pub fn with_dimensions(mut self, dimensions: PixelSize) -> Self {
        self.dimensions = Some(dimensions);
        self
    }

    pub fn with_frame_rate(mut self, frame_rate: f64) -> Self {
        if frame_rate.is_finite() && frame_rate > 0.0 {
            self.frame_rate = Some(frame_rate);
        }
        self
    }

    pub fn with_frame_schedule(mut self, frame_schedule: FrameSchedule) -> Self {
        self.frame_schedule = Some(frame_schedule);
        self
    }

    pub fn with_audio(mut self, audio: AudioFacts) -> Self {
        self.audio = Some(audio);
        self
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    pub fn media_type(&self) -> Option<MediaType> {
        self.media_type
    }

    pub fn size_bytes(&self) -> Option<u64> {
        self.size_bytes
    }

    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    pub fn dimensions(&self) -> Option<PixelSize> {
        self.dimensions
    }

    pub fn frame_rate(&self) -> Option<f64> {
        self.frame_rate
    }

    pub fn is_variable_frame_rate(&self) -> Option<bool> {
        self.frame_schedule
            .as_ref()
            .map(FrameSchedule::is_variable_frame_rate)
    }

    pub fn frame_schedule(&self) -> Option<&FrameSchedule> {
        self.frame_schedule.as_ref()
    }

    pub fn audio(&self) -> Option<&AudioFacts> {
        self.audio.as_ref()
    }

    pub fn presentation_duration(&self) -> Option<Duration> {
        let scheduled = self
            .frame_schedule
            .as_ref()
            .filter(|schedule| !schedule.is_empty())
            .map(FrameSchedule::end_time);
        match (self.duration, scheduled) {
            (Some(duration), Some(scheduled)) => Some(duration.max(scheduled)),
            (Some(duration), None) => Some(duration),
            (None, Some(scheduled)) => Some(scheduled),
            (None, None) => None,
        }
    }

    pub fn select_frame(
        &self,
        selector: FrameSelector,
    ) -> Result<FrameLocation, FrameSelectionError> {
        if self.media_type != Some(MediaType::Video) && self.frame_schedule.is_none() {
            return Err(FrameSelectionError::NoVideo);
        }
        let schedule = self
            .frame_schedule
            .as_ref()
            .ok_or(FrameSelectionError::FrameScheduleUnavailable)?;
        let duration = self.presentation_duration();
        if matches!(selector, FrameSelector::At(..)) && duration.is_none() {
            return Err(FrameSelectionError::DurationUnavailable);
        }
        schedule.select(selector, duration)
    }

    pub fn frames_in_range(
        &self,
        range: MediaTimeRange,
    ) -> Result<Vec<FrameLocation>, FrameSelectionError> {
        if self.media_type != Some(MediaType::Video) && self.frame_schedule.is_none() {
            return Err(FrameSelectionError::NoVideo);
        }
        let schedule = self
            .frame_schedule
            .as_ref()
            .ok_or(FrameSelectionError::FrameScheduleUnavailable)?;
        schedule.frames_in_range(range, self.presentation_duration())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AudioFacts {
    sample_rate: Option<u32>,
    channels: Option<u16>,
}

impl AudioFacts {
    pub const fn new() -> Self {
        Self {
            sample_rate: None,
            channels: None,
        }
    }

    pub const fn with_sample_rate(mut self, sample_rate: u32) -> Self {
        self.sample_rate = Some(sample_rate);
        self
    }

    pub const fn with_channels(mut self, channels: u16) -> Self {
        self.channels = Some(channels);
        self
    }

    pub const fn sample_rate(self) -> Option<u32> {
        self.sample_rate
    }

    pub const fn channels(self) -> Option<u16> {
        self.channels
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ScheduledFrame {
    presentation_time: Duration,
    duration: Duration,
}

impl ScheduledFrame {
    pub const fn new(presentation_time: Duration, duration: Duration) -> Self {
        Self {
            presentation_time,
            duration,
        }
    }

    pub const fn presentation_time(self) -> Duration {
        self.presentation_time
    }

    pub const fn duration(self) -> Duration {
        self.duration
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameSchedule {
    origin: Duration,
    frames: Vec<ScheduledFrame>,
}

impl FrameSchedule {
    pub fn new(frames: Vec<ScheduledFrame>) -> Result<Self, FrameScheduleError> {
        if frames.is_empty() {
            return Ok(Self::default());
        }
        let origin = frames
            .first()
            .map(|frame| frame.presentation_time)
            .unwrap_or(Duration::ZERO);
        let mut normalized = Vec::with_capacity(frames.len());
        let mut previous = None;
        for (index, frame) in frames.iter().enumerate() {
            if let Some(previous) = previous
                && frame.presentation_time <= previous
            {
                return Err(FrameScheduleError::NonIncreasingPresentationTime { index });
            }
            previous = Some(frame.presentation_time);
            let presentation_time = frame.presentation_time.saturating_sub(origin);
            let duration = match frames.get(index + 1) {
                Some(next) => next
                    .presentation_time
                    .saturating_sub(frame.presentation_time),
                None => frame.duration,
            };
            normalized.push(ScheduledFrame {
                presentation_time,
                duration,
            });
        }
        Ok(Self {
            origin,
            frames: normalized,
        })
    }

    pub fn from_presentation_times(
        mut times: Vec<Duration>,
        end: Option<Duration>,
    ) -> Result<Self, FrameScheduleError> {
        times.sort_unstable();
        times.dedup();
        let origin = times.first().copied().unwrap_or(Duration::ZERO);
        let frames = times
            .iter()
            .enumerate()
            .map(|(index, time)| {
                let presentation_time = time.saturating_sub(origin);
                let duration = match times.get(index + 1) {
                    Some(next) => next.saturating_sub(*time),
                    None => end.map_or(Duration::ZERO, |end| end.saturating_sub(presentation_time)),
                };
                ScheduledFrame::new(presentation_time, duration)
            })
            .collect();
        Ok(Self { origin, frames })
    }

    pub fn origin(&self) -> Duration {
        self.origin
    }

    pub fn frames(&self) -> &[ScheduledFrame] {
        &self.frames
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn end_time(&self) -> Duration {
        self.frames
            .last()
            .map(|frame| frame.presentation_time.saturating_add(frame.duration))
            .unwrap_or(Duration::ZERO)
    }

    pub fn is_variable_frame_rate(&self) -> bool {
        let Some(first) = self.frames.first() else {
            return false;
        };
        let tolerance = Duration::from_millis(1);
        let reference = first.duration;
        self.frames
            .iter()
            .skip(1)
            .any(|frame| frame.duration.abs_diff(reference) > tolerance)
    }

    pub fn select(
        &self,
        selector: FrameSelector,
        duration: Option<Duration>,
    ) -> Result<FrameLocation, FrameSelectionError> {
        match selector {
            FrameSelector::First => self.location(0),
            FrameSelector::Last => {
                let index = self
                    .frames
                    .len()
                    .checked_sub(1)
                    .ok_or(FrameSelectionError::NoDisplayableFrame)?;
                self.location(index)
            }
            FrameSelector::Index(index) => {
                let position =
                    usize::try_from(index).map_err(|_| FrameSelectionError::OutOfBounds {
                        index: Some(index),
                        duration,
                    })?;
                self.location(position)
                    .map_err(|_| FrameSelectionError::OutOfBounds {
                        index: Some(index),
                        duration,
                    })
            }
            FrameSelector::At(time) => self.at(time, duration),
            FrameSelector::Ratio { basis_points } => {
                if basis_points > 10_000 {
                    return Err(FrameSelectionError::InvalidRatio { basis_points });
                }
                if basis_points == 10_000 {
                    return self.select(FrameSelector::Last, duration);
                }
                let duration = duration.ok_or(FrameSelectionError::DurationUnavailable)?;
                let scaled = duration.as_nanos().saturating_mul(u128::from(basis_points)) / 10_000;
                let time = Duration::from_nanos(u64::try_from(scaled).unwrap_or(u64::MAX));
                self.at(time, Some(duration))
            }
        }
    }

    pub fn frames_in_range(
        &self,
        range: MediaTimeRange,
        duration: Option<Duration>,
    ) -> Result<Vec<FrameLocation>, FrameSelectionError> {
        let duration = duration.ok_or(FrameSelectionError::DurationUnavailable)?;
        if self.frames.is_empty() {
            return Err(FrameSelectionError::NoDisplayableFrame);
        }
        if range.end() > duration {
            return Err(FrameSelectionError::OutOfBounds {
                index: None,
                duration: Some(duration),
            });
        }
        let start = match self
            .frames
            .binary_search_by_key(&range.start(), |frame| frame.presentation_time)
        {
            Ok(index) => index,
            Err(0) => 0,
            Err(index) => index - 1,
        };
        let mut locations = Vec::new();
        for (index, frame) in self.frames.iter().enumerate().skip(start) {
            if frame.presentation_time >= range.end() {
                break;
            }
            locations.push(self.location(index)?);
        }
        Ok(locations)
    }

    fn at(
        &self,
        time: Duration,
        duration: Option<Duration>,
    ) -> Result<FrameLocation, FrameSelectionError> {
        if self.frames.is_empty() {
            return Err(FrameSelectionError::NoDisplayableFrame);
        }
        if let Some(duration) = duration
            && time >= duration
        {
            return Err(FrameSelectionError::OutOfBounds {
                index: None,
                duration: Some(duration),
            });
        }
        let index = match self
            .frames
            .binary_search_by_key(&time, |frame| frame.presentation_time)
        {
            Ok(index) => index,
            Err(0) => 0,
            Err(index) => index - 1,
        };
        self.location(index)
    }

    fn location(&self, index: usize) -> Result<FrameLocation, FrameSelectionError> {
        self.frames
            .get(index)
            .map(|frame| FrameLocation {
                index: u64::try_from(index).unwrap_or(u64::MAX),
                presentation_time: frame.presentation_time,
                media_time: self.origin.saturating_add(frame.presentation_time),
                duration: frame.duration,
            })
            .ok_or(FrameSelectionError::NoDisplayableFrame)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameScheduleError {
    NonIncreasingPresentationTime { index: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameSelector {
    First,
    Last,
    At(Duration),
    Index(u64),
    Ratio { basis_points: u16 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameLocation {
    index: u64,
    presentation_time: Duration,
    media_time: Duration,
    duration: Duration,
}

impl FrameLocation {
    pub const fn index(self) -> u64 {
        self.index
    }

    pub const fn presentation_time(self) -> Duration {
        self.presentation_time
    }

    pub const fn media_time(self) -> Duration {
        self.media_time
    }

    pub const fn timeline_origin(self) -> Duration {
        self.media_time.saturating_sub(self.presentation_time)
    }

    pub const fn duration(self) -> Duration {
        self.duration
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameSelectionError {
    NoVideo,
    FrameScheduleUnavailable,
    NoDisplayableFrame,
    DurationUnavailable,
    InvalidRatio {
        basis_points: u16,
    },
    OutOfBounds {
        index: Option<u64>,
        duration: Option<Duration>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MediaTimeRange {
    start: Duration,
    end: Duration,
}

impl MediaTimeRange {
    pub fn new(start: Duration, end: Duration) -> Result<Self, PlaybackError> {
        if end <= start {
            return Err(PlaybackError::InvalidRequest);
        }
        Ok(Self { start, end })
    }

    pub const fn start(self) -> Duration {
        self.start
    }

    pub const fn end(self) -> Duration {
        self.end
    }

    pub fn duration(self) -> Duration {
        self.end.saturating_sub(self.start)
    }

    pub fn contains(self, time: Duration) -> bool {
        self.start <= time && time < self.end
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFactRequest {
    path: PathBuf,
    revision: String,
    requirements: FactRequirements,
}

impl MediaFactRequest {
    pub fn new(path: PathBuf, revision: impl Into<String>) -> Self {
        Self {
            path,
            revision: revision.into(),
            requirements: FactRequirements::new(),
        }
    }

    pub fn with_requirements(mut self, requirements: FactRequirements) -> Self {
        self.requirements = requirements;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn requirements(&self) -> FactRequirements {
        self.requirements
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameExtractionRequest {
    path: PathBuf,
    revision: String,
    presentation_time: Duration,
    media_time: Duration,
    max_size: PixelSize,
}

impl FrameExtractionRequest {
    pub fn new(
        path: PathBuf,
        revision: impl Into<String>,
        location: FrameLocation,
        max_size: PixelSize,
    ) -> Result<Self, PlaybackError> {
        if max_size.0 == 0
            || max_size.1 == 0
            || max_size.0 > MAX_EXTRACTION_FRAME
            || max_size.1 > MAX_EXTRACTION_FRAME
        {
            return Err(PlaybackError::InvalidRequest);
        }
        Ok(Self {
            path,
            revision: revision.into(),
            presentation_time: location.presentation_time(),
            media_time: location.media_time(),
            max_size,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub const fn presentation_time(&self) -> Duration {
        self.presentation_time
    }

    pub const fn media_time(&self) -> Duration {
        self.media_time
    }

    pub const fn timeline_origin(&self) -> Duration {
        self.media_time.saturating_sub(self.presentation_time)
    }

    pub const fn max_size(&self) -> PixelSize {
        self.max_size
    }
}

pub struct ExtractedFrame {
    presentation_time: Duration,
    media_time: Duration,
    frame: BgraFrame,
}

impl ExtractedFrame {
    pub(crate) fn new(presentation_time: Duration, media_time: Duration, frame: BgraFrame) -> Self {
        Self {
            presentation_time,
            media_time,
            frame,
        }
    }

    pub const fn presentation_time(&self) -> Duration {
        self.presentation_time
    }

    pub const fn media_time(&self) -> Duration {
        self.media_time
    }

    pub fn frame(&self) -> &BgraFrame {
        &self.frame
    }

    pub fn into_parts(self) -> (Duration, Duration, BgraFrame) {
        (self.presentation_time, self.media_time, self.frame)
    }
}

pub(crate) fn mime_type_for_path(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let mime_type = match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "weba" => "audio/webm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "heic" | "heif" => "image/heic",
        _ => return None,
    };
    Some(mime_type)
}

pub(crate) fn media_type_for_mime(mime_type: &str) -> Option<MediaType> {
    if mime_type.starts_with("image/") {
        Some(MediaType::Image)
    } else if mime_type.starts_with("video/") {
        Some(MediaType::Video)
    } else if mime_type.starts_with("audio/") {
        Some(MediaType::Audio)
    } else {
        None
    }
}

pub(crate) fn trim_frame_times_to_display(
    mut times: Vec<Duration>,
    display_end: Option<Duration>,
) -> Vec<Duration> {
    let Some(display_end) = display_end else {
        return times;
    };
    let origin = times.iter().copied().min().unwrap_or(Duration::ZERO);
    times.retain(|time| time.saturating_sub(origin) < display_end);
    times
}

pub trait MediaFactsBackend: Send + Sync {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError>;

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ClipContent {
    Video {
        first_frame: u64,
        frame_count: u64,
        has_audio: bool,
    },
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClipMaterializationRequest {
    path: PathBuf,
    revision: String,
    range: MediaTimeRange,
    content: ClipContent,
    clip_start: Duration,
    clip_end: Duration,
    media_start: Duration,
    media_end: Duration,
    last_frame_presentation: Duration,
}

impl ClipMaterializationRequest {
    pub fn video(
        facts: &MediaFacts,
        path: PathBuf,
        revision: impl Into<String>,
        range: MediaTimeRange,
    ) -> Result<Self, FrameSelectionError> {
        let locations = facts.frames_in_range(range)?;
        let first = locations
            .first()
            .copied()
            .ok_or(FrameSelectionError::NoDisplayableFrame)?;
        let last = locations
            .last()
            .copied()
            .ok_or(FrameSelectionError::NoDisplayableFrame)?;
        let frame_count =
            u64::try_from(locations.len()).map_err(|_| FrameSelectionError::NoDisplayableFrame)?;
        Ok(Self {
            path,
            revision: revision.into(),
            range,
            content: ClipContent::Video {
                first_frame: first.index(),
                frame_count,
                has_audio: facts.audio().is_some(),
            },
            clip_start: first.presentation_time(),
            clip_end: last.presentation_time().saturating_add(last.duration()),
            media_start: first.media_time(),
            media_end: last.media_time().saturating_add(last.duration()),
            last_frame_presentation: last.presentation_time(),
        })
    }

    pub fn audio(path: PathBuf, revision: impl Into<String>, range: MediaTimeRange) -> Self {
        Self {
            path,
            revision: revision.into(),
            range,
            content: ClipContent::Audio,
            clip_start: range.start(),
            clip_end: range.end(),
            media_start: range.start(),
            media_end: range.end(),
            last_frame_presentation: range.end(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn range(&self) -> MediaTimeRange {
        self.range
    }

    pub fn content(&self) -> ClipContent {
        self.content
    }

    pub fn clip_start(&self) -> Duration {
        self.clip_start
    }

    pub fn clip_end(&self) -> Duration {
        self.clip_end
    }

    pub fn clip_duration(&self) -> Duration {
        self.clip_end.saturating_sub(self.clip_start)
    }

    pub fn media_clip_start(&self) -> Duration {
        self.media_start
    }

    pub fn media_clip_end(&self) -> Duration {
        self.media_end
    }

    pub fn last_frame_presentation(&self) -> Duration {
        self.last_frame_presentation
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MaterializedClip {
    bytes: Vec<u8>,
    mime_type: String,
    clip_start: Duration,
    clip_end: Duration,
    frame_count: u64,
}

impl MaterializedClip {
    pub fn new(
        bytes: Vec<u8>,
        mime_type: impl Into<String>,
        clip_start: Duration,
        clip_end: Duration,
        frame_count: u64,
    ) -> Result<Self, ClipMaterializationError> {
        let mime_type = mime_type.into();
        if bytes.is_empty() || mime_type.is_empty() || clip_end <= clip_start {
            return Err(ClipMaterializationError::InvalidRequest);
        }
        Ok(Self {
            bytes,
            mime_type,
            clip_start,
            clip_end,
            frame_count,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn clip_start(&self) -> Duration {
        self.clip_start
    }

    pub fn clip_end(&self) -> Duration {
        self.clip_end
    }

    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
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
    pub fn code(&self) -> types::ErrorCode {
        match self {
            Self::CapabilityUnavailable => types::ErrorCode::from_static("media.clip_unavailable"),
            Self::InvalidRequest => types::ErrorCode::from_static("media.clip_invalid_input"),
            Self::Cancelled => types::ErrorCode::from_static("media.clip_cancelled"),
            Self::InputUnavailable => types::ErrorCode::from_static("media.clip_input_unavailable"),
            Self::DecodeFailed => types::ErrorCode::from_static("media.clip_decode_failed"),
            Self::EncodeFailed => types::ErrorCode::from_static("media.clip_encode_failed"),
            Self::ExactBoundaryUnavailable => {
                types::ErrorCode::from_static("media.clip_exact_boundary_unavailable")
            }
            Self::MissingAudioTrack => types::ErrorCode::from_static("media.clip_audio_missing"),
            Self::TooLarge => types::ErrorCode::from_static("media.clip_too_large"),
            Self::TimedOut => types::ErrorCode::from_static("media.clip_timeout"),
        }
    }
}

pub trait ClipMaterializer: Send + Sync {
    fn materialize_clip(
        &self,
        request: &ClipMaterializationRequest,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError>;
}

#[derive(Default)]
pub struct FakeClipMaterializer {
    state: Mutex<FakeClipState>,
}

#[derive(Default)]
struct FakeClipState {
    results: Vec<(PathBuf, Result<MaterializedClip, ClipMaterializationError>)>,
    requests: Vec<ClipMaterializationRequest>,
}

impl FakeClipMaterializer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_result(&self, path: PathBuf, clip: MaterializedClip) {
        let mut state = self.lock();
        state.results.retain(|(candidate, _)| candidate != &path);
        state.results.push((path, Ok(clip)));
    }

    pub fn set_error(&self, path: PathBuf, error: ClipMaterializationError) {
        let mut state = self.lock();
        state.results.retain(|(candidate, _)| candidate != &path);
        state.results.push((path, Err(error)));
    }

    pub fn requests(&self) -> Vec<ClipMaterializationRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> MutexGuard<'_, FakeClipState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl ClipMaterializer for FakeClipMaterializer {
    fn materialize_clip(
        &self,
        request: &ClipMaterializationRequest,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        if cancel.is_cancelled() {
            return Err(ClipMaterializationError::Cancelled);
        }
        let mut state = self.lock();
        state.requests.push(request.clone());
        state
            .results
            .iter()
            .find(|(path, _)| path == request.path())
            .map(|(_, result)| result.clone())
            .unwrap_or(Err(ClipMaterializationError::CapabilityUnavailable))
    }
}

#[derive(Default)]
pub struct FakeMediaFactsBackend {
    state: Mutex<FakeMediaFactsState>,
}

#[derive(Default)]
struct FakeMediaFactsState {
    facts: Vec<(PathBuf, Result<MediaFacts, PlaybackError>)>,
    frame_errors: Vec<(PathBuf, PlaybackError)>,
    fact_requests: Vec<MediaFactRequest>,
    frame_requests: Vec<FrameExtractionRequest>,
}

impl FakeMediaFactsBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_facts(&self, path: PathBuf, facts: MediaFacts) {
        let mut state = self.lock();
        state.facts.retain(|(candidate, _)| candidate != &path);
        state.facts.push((path, Ok(facts)));
    }

    pub fn set_facts_error(&self, path: PathBuf, error: PlaybackError) {
        let mut state = self.lock();
        state.facts.retain(|(candidate, _)| candidate != &path);
        state.facts.push((path, Err(error)));
    }

    pub fn set_frame_error(&self, path: PathBuf, error: PlaybackError) {
        let mut state = self.lock();
        state
            .frame_errors
            .retain(|(candidate, _)| candidate != &path);
        state.frame_errors.push((path, error));
    }

    pub fn fact_requests(&self) -> Vec<MediaFactRequest> {
        self.lock().fact_requests.clone()
    }

    pub fn frame_requests(&self) -> Vec<FrameExtractionRequest> {
        self.lock().frame_requests.clone()
    }

    fn lock(&self) -> MutexGuard<'_, FakeMediaFactsState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl MediaFactsBackend for FakeMediaFactsBackend {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError> {
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        let mut state = self.lock();
        state.fact_requests.push(request.clone());
        state
            .facts
            .iter()
            .find(|(path, _)| path == request.path())
            .map(|(_, result)| result.clone())
            .unwrap_or(Err(PlaybackError::FileMissing))
    }

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError> {
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        let mut state = self.lock();
        state.frame_requests.push(request.clone());
        if let Some((_, error)) = state
            .frame_errors
            .iter()
            .find(|(path, _)| path == request.path())
        {
            return Err(error.clone());
        }
        let frame = fake_frame(request.max_size())?;
        Ok(ExtractedFrame::new(
            request.presentation_time(),
            request.media_time(),
            frame,
        ))
    }
}

fn fake_frame(size: PixelSize) -> Result<BgraFrame, PlaybackError> {
    let width = usize::try_from(size.0).map_err(|_| PlaybackError::InvalidRequest)?;
    let height = usize::try_from(size.1).map_err(|_| PlaybackError::InvalidRequest)?;
    let length = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(PlaybackError::InvalidRequest)?;
    BgraFrame::new(size, vec![0; length]).map_err(|_| PlaybackError::InvalidRequest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_samples_after_the_normalized_display_end() {
        let times = vec![
            Duration::from_millis(500),
            Duration::from_millis(600),
            Duration::from_millis(700),
            Duration::from_millis(900),
        ];
        assert_eq!(
            trim_frame_times_to_display(times.clone(), Some(Duration::from_millis(300))),
            vec![
                Duration::from_millis(500),
                Duration::from_millis(600),
                Duration::from_millis(700)
            ]
        );
        assert_eq!(trim_frame_times_to_display(times, None).len(), 4);
    }
}
