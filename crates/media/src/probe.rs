use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use types::CancellationToken;

const RENDER_POLL_INTERVAL: Duration = Duration::from_millis(50);
const RENDER_MAX_RUNTIME: Duration = Duration::from_secs(60 * 60);
const PROBE_MAX_RUNTIME: Duration = Duration::from_secs(30);
const MAX_STDERR_BYTES: u64 = 64 * 1024;
const MAX_PROBE_STDOUT_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaProbeError {
    ToolUnavailable(String),
    IoFailure(String),
    CommandFailed { tool: String, stderr: String },
    InvalidSpec(String),
    Cancelled,
    TimedOut,
}

impl std::fmt::Display for MediaProbeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolUnavailable(tool) => {
                write!(formatter, "required media tool unavailable: {tool}")
            }
            Self::IoFailure(message) => write!(formatter, "media probe I/O error: {message}"),
            Self::CommandFailed { tool, stderr } => {
                write!(formatter, "{tool} failed: {}", stderr.trim())
            }
            Self::InvalidSpec(message) => write!(formatter, "invalid title card spec: {message}"),
            Self::Cancelled => write!(formatter, "media probe command cancelled"),
            Self::TimedOut => write!(formatter, "media probe command timed out"),
        }
    }
}

impl std::error::Error for MediaProbeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConcatAudio {
    Silence,
    Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssembledFilmProfile {
    Export,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcatSegment {
    pub visual_path: PathBuf,
    pub duration_ms: u64,
    pub audio: ConcatAudio,
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
}

impl ConcatSegment {
    pub fn end_ms(&self) -> u64 {
        self.trim_end_ms
            .map_or(self.duration_ms, |end| end.min(self.duration_ms))
    }

    pub fn effective_duration_ms(&self) -> u64 {
        self.end_ms().saturating_sub(self.trim_start_ms)
    }

    fn picture_end_ms(&self) -> u64 {
        self.end_ms()
            .max(self.trim_start_ms.saturating_add(MIN_PICTURE_WINDOW_MS))
    }

    fn frame_count(&self, fps: u32) -> u64 {
        let scaled = self.effective_duration_ms().saturating_mul(u64::from(fps));
        (scaled.saturating_add(500) / 1000).max(1)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioMixTrackRole {
    #[default]
    Dialogue,
    Sfx,
    Bgm,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct AudioOverlayClip {
    pub path: PathBuf,
    pub role: AudioMixTrackRole,
    pub start_ms: u64,
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
    pub duration_ms: u64,
    pub gain_db: f32,
    pub fade_in_ms: u64,
    pub fade_out_ms: u64,
}

impl AudioOverlayClip {
    fn end_ms(&self) -> u64 {
        self.trim_end_ms
            .map_or(self.duration_ms, |end| end.min(self.duration_ms))
    }

    fn effective_duration_ms(&self) -> u64 {
        self.end_ms().saturating_sub(self.trim_start_ms)
    }

    fn filter(&self, input: usize, index: usize) -> String {
        let effective_ms = self.effective_duration_ms();
        let mut filter = format!(
            "[{input}:a]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS,{MIX_AUDIO_FORMAT},volume={:.1}dB",
            seconds(self.trim_start_ms),
            seconds(self.end_ms()),
            self.gain_db
        );
        let fade_in_ms = self.fade_in_ms.min(effective_ms);
        if fade_in_ms > 0 {
            filter.push_str(&format!(",afade=t=in:st=0:d={:.3}", seconds(fade_in_ms)));
        }
        let fade_out_ms = self.fade_out_ms.min(effective_ms);
        if fade_out_ms > 0 {
            filter.push_str(&format!(
                ",afade=t=out:st={:.3}:d={:.3}",
                seconds(effective_ms - fade_out_ms),
                seconds(fade_out_ms)
            ));
        }
        filter.push_str(&format!(",adelay={0}|{0}[o{index}]", self.start_ms));
        filter
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct AssembledFilmMixOptions {
    pub source_gain_db: f32,
    pub source_muted: bool,
    pub overlays: Vec<AudioOverlayClip>,
    pub bgm_ducking_db: Option<f32>,
    pub target_lufs: Option<f32>,
    pub burn_subtitles_srt: Option<PathBuf>,
}

const MIX_AUDIO_FORMAT: &str = "aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo";
const MIN_PICTURE_WINDOW_MS: u64 = 100;
const TITLE_CARD_DURATION_MIN: f64 = 0.5;
const TITLE_CARD_DURATION_MAX: f64 = 60.0;
const TITLE_CARD_FADE_MAX: f64 = 3.0;
const TITLE_CARD_TEXT_FADE_SECONDS: f64 = 0.6;
const TITLE_CARD_MAX_ZOOM: f64 = 0.12;
const TITLE_CARD_TEXT_SHADOW_OFFSET: u32 = 2;

static TITLE_CARD_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardLayout {
    #[default]
    Center,
    LowerThird,
    TopLeft,
    BottomLeft,
    None,
}

impl TitleCardLayout {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "center" => Some(Self::Center),
            "lower-third" => Some(Self::LowerThird),
            "top-left" => Some(Self::TopLeft),
            "bottom-left" => Some(Self::BottomLeft),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::LowerThird => "lower-third",
            Self::TopLeft => "top-left",
            Self::BottomLeft => "bottom-left",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardFontSize {
    Small,
    Medium,
    #[default]
    Large,
    XLarge,
}

impl TitleCardFontSize {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "small" => Some(Self::Small),
            "medium" => Some(Self::Medium),
            "large" => Some(Self::Large),
            "xlarge" => Some(Self::XLarge),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
            Self::XLarge => "xlarge",
        }
    }

    fn height_fraction(self) -> f64 {
        match self {
            Self::Small => 0.045,
            Self::Medium => 0.065,
            Self::Large => 0.085,
            Self::XLarge => 0.12,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardTextStyle {
    Plain,
    #[default]
    Shadow,
    Box,
}

impl TitleCardTextStyle {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "plain" => Some(Self::Plain),
            "shadow" => Some(Self::Shadow),
            "box" => Some(Self::Box),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Shadow => "shadow",
            Self::Box => "box",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardFit {
    #[default]
    Cover,
    Contain,
}

impl TitleCardFit {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "cover" => Some(Self::Cover),
            "contain" => Some(Self::Contain),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardMotion {
    #[default]
    Static,
    PushIn,
    PullOut,
    PanLeft,
    PanRight,
}

impl TitleCardMotion {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "static" => Some(Self::Static),
            "push-in" => Some(Self::PushIn),
            "pull-out" => Some(Self::PullOut),
            "pan-left" => Some(Self::PanLeft),
            "pan-right" => Some(Self::PanRight),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::PushIn => "push-in",
            Self::PullOut => "pull-out",
            Self::PanLeft => "pan-left",
            Self::PanRight => "pan-right",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleCardLook {
    #[default]
    None,
    Dim,
    Mono,
    Sepia,
    Blur,
}

impl TitleCardLook {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "none" => Some(Self::None),
            "dim" => Some(Self::Dim),
            "mono" => Some(Self::Mono),
            "sepia" => Some(Self::Sepia),
            "blur" => Some(Self::Blur),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Dim => "dim",
            Self::Mono => "mono",
            Self::Sepia => "sepia",
            Self::Blur => "blur",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TitleCardSpec {
    pub text: String,
    pub text_file: Option<PathBuf>,
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub background_image: Option<PathBuf>,
    pub background_color: String,
    pub layout: TitleCardLayout,
    pub font_size: TitleCardFontSize,
    pub text_color: String,
    pub text_style: TitleCardTextStyle,
    pub fit: TitleCardFit,
    pub motion: TitleCardMotion,
    pub look: TitleCardLook,
    pub fade_in_seconds: f64,
    pub fade_out_seconds: f64,
    pub text_fade: bool,
    pub font_file: PathBuf,
}

impl Default for TitleCardSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            text_file: None,
            duration_seconds: 5.0,
            width: 1920,
            height: 1080,
            fps: 24,
            background_image: None,
            background_color: "#000000".to_owned(),
            layout: TitleCardLayout::Center,
            font_size: TitleCardFontSize::Large,
            text_color: "#FFFFFF".to_owned(),
            text_style: TitleCardTextStyle::Shadow,
            fit: TitleCardFit::Cover,
            motion: TitleCardMotion::Static,
            look: TitleCardLook::None,
            fade_in_seconds: 0.5,
            fade_out_seconds: 0.5,
            text_fade: true,
            font_file: PathBuf::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TitleCardMode {
    Video { output: PathBuf },
    Frame { at_seconds: f64, output: PathBuf },
}

struct TemporaryTextFile {
    path: PathBuf,
}

impl TemporaryTextFile {
    fn create(contents: &str) -> Result<Self, MediaProbeError> {
        for _ in 0..16 {
            let sequence = TITLE_CARD_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let mut first = RandomState::new().build_hasher();
            first.write_u32(std::process::id());
            first.write_u64(sequence);
            let high = first.finish();
            let mut second = RandomState::new().build_hasher();
            second.write_u64(high);
            second.write_u64(sequence);
            let low = second.finish();
            let path = std::env::temp_dir().join(format!(
                "openflow-title-card-text-{high:016x}{low:016x}.txt"
            ));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(contents.as_bytes()) {
                        drop(file);
                        match std::fs::remove_file(&path) {
                            Ok(()) => {}
                            Err(remove_error)
                                if remove_error.kind() == std::io::ErrorKind::NotFound => {}
                            Err(remove_error) => {
                                logging::debug!(
                                    state = "degraded",
                                    reason = %remove_error,
                                    "media.title_card_temporary_cleanup_failed"
                                );
                            }
                        }
                        return Err(MediaProbeError::IoFailure(error.to_string()));
                    }
                    return Ok(Self { path });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(MediaProbeError::IoFailure(error.to_string())),
            }
        }
        Err(MediaProbeError::IoFailure(
            "could not create a temporary title card text file".to_owned(),
        ))
    }
}

impl Drop for TemporaryTextFile {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    reason = %error,
                    "media.title_card_temporary_cleanup_failed"
                );
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct FfmpegRenderer {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl FfmpegRenderer {
    pub fn new(ffmpeg: PathBuf, ffprobe: PathBuf) -> Self {
        Self { ffmpeg, ffprobe }
    }

    pub fn supports_drawtext(&self) -> Result<bool, MediaProbeError> {
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-hide_banner", "-filters"]);
        let output = run_bounded_command(
            &mut command,
            PROBE_MAX_RUNTIME,
            MAX_PROBE_STDOUT_BYTES,
            MAX_STDERR_BYTES,
        )?;
        if !output.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(parse_drawtext_filter_support(&String::from_utf8_lossy(
            &output.stdout,
        )))
    }

    pub fn render_title_card(
        &self,
        spec: &TitleCardSpec,
        output_path: &Path,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, MediaProbeError> {
        self.render_title_card_with_mode(
            spec,
            &TitleCardMode::Video {
                output: output_path.to_path_buf(),
            },
            output_path,
            cancel,
        )
    }

    pub fn render_title_card_frame(
        &self,
        spec: &TitleCardSpec,
        at_seconds: f64,
        output_png: &Path,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, MediaProbeError> {
        self.render_title_card_with_mode(
            spec,
            &TitleCardMode::Frame {
                at_seconds,
                output: output_png.to_path_buf(),
            },
            output_png,
            cancel,
        )
    }

    fn render_title_card_with_mode(
        &self,
        spec: &TitleCardSpec,
        mode: &TitleCardMode,
        output_path: &Path,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, MediaProbeError> {
        if cancel.is_cancelled() {
            return Err(MediaProbeError::Cancelled);
        }
        let needs_text_file = !spec.text.trim().is_empty() && spec.layout != TitleCardLayout::None;
        let staged_text_file = spec
            .text_file
            .as_ref()
            .filter(|path| !path.as_os_str().is_empty() && path.is_file());
        let temporary = if needs_text_file && staged_text_file.is_none() {
            Some(TemporaryTextFile::create(&spec.text)?)
        } else {
            None
        };
        let mut prepared = spec.clone();
        if let Some(file) = &temporary {
            prepared.text_file = Some(file.path.clone());
        }
        let args = build_title_card_ffmpeg_args(&prepared, mode)?;
        if cancel.is_cancelled() {
            return Err(MediaProbeError::Cancelled);
        }
        let started = Instant::now();
        let existed_before = output_path.exists();
        let mut child = Command::new(&self.ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                logging::warn!(
                    operation = "render_title_card",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_title_card_failed"
                );
                match error.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                        MediaProbeError::ToolUnavailable("ffmpeg".to_owned())
                    }
                    _ => MediaProbeError::IoFailure(error.to_string()),
                }
            })?;
        let reader = child
            .stderr
            .take()
            .map(|pipe| thread::spawn(move || read_bounded(pipe, MAX_STDERR_BYTES)));
        let wait_result = wait_for_render(&mut child, cancel, started);
        let stderr_bytes = match reader {
            Some(reader) => match reader.join() {
                Ok(bytes) => bytes,
                Err(_) => {
                    logging::debug!(
                        state = "degraded",
                        "title card stderr reader terminated unexpectedly"
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let status = match wait_result {
            Ok(status) => status,
            Err(error) => {
                if !existed_before {
                    remove_partial_output(output_path);
                }
                if !matches!(error, MediaProbeError::Cancelled) {
                    logging::warn!(
                        operation = "render_title_card",
                        error.code = "media.encode_failed",
                        duration_ms = started.elapsed().as_millis() as u64,
                        "media.render_title_card_failed"
                    );
                }
                return Err(error);
            }
        };
        if !status.success() {
            if !existed_before {
                remove_partial_output(output_path);
            }
            logging::warn!(
                operation = "render_title_card",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_title_card_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
            });
        }
        let metadata = match std::fs::metadata(output_path) {
            Ok(metadata) => metadata,
            Err(error) => {
                if !existed_before {
                    remove_partial_output(output_path);
                }
                logging::warn!(
                    operation = "render_title_card",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_title_card_failed"
                );
                return Err(MediaProbeError::IoFailure(error.to_string()));
            }
        };
        if metadata.len() == 0 {
            if !existed_before {
                remove_partial_output(output_path);
            }
            logging::warn!(
                operation = "render_title_card",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_title_card_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "title card render produced an empty file".into(),
            });
        }
        logging::info!(
            operation = "render_title_card",
            bytes = metadata.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "media.render_title_card_completed"
        );
        Ok(output_path.to_path_buf())
    }

    pub fn probe_duration_ms(&self, path: &Path) -> Result<u64, MediaProbeError> {
        let mut command = Command::new(&self.ffprobe);
        command
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path);
        let output = run_bounded_command(
            &mut command,
            PROBE_MAX_RUNTIME,
            MAX_PROBE_STDOUT_BYTES,
            MAX_STDERR_BYTES,
        )?;
        if !output.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        let raw = String::from_utf8_lossy(&output.stdout);
        let seconds = raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0);
        let Some(seconds) = seconds else {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: "invalid media duration".into(),
            });
        };
        Ok((seconds * 1000.0).round() as u64)
    }

    pub fn has_audio_stream(&self, path: &Path) -> Result<bool, MediaProbeError> {
        let mut command = Command::new(&self.ffprobe);
        command
            .args([
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=index",
                "-of",
                "csv=p=0",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path);
        let output = run_bounded_command(
            &mut command,
            PROBE_MAX_RUNTIME,
            MAX_STDERR_BYTES,
            MAX_STDERR_BYTES,
        )?;
        if !output.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
    }

    pub fn render_assembled_film(
        &self,
        segments: &[ConcatSegment],
        width: u32,
        height: u32,
        fps: u32,
        output_path: &Path,
        profile: AssembledFilmProfile,
        cancel: &CancellationToken,
        progress: Arc<dyn Fn(f32) + Send + Sync>,
    ) -> Result<PathBuf, MediaProbeError> {
        self.render_assembled_film_with_mix(
            segments,
            width,
            height,
            fps,
            output_path,
            profile,
            None,
            cancel,
            progress,
        )
    }

    pub fn render_assembled_film_with_mix(
        &self,
        segments: &[ConcatSegment],
        width: u32,
        height: u32,
        fps: u32,
        output_path: &Path,
        profile: AssembledFilmProfile,
        mix: Option<&AssembledFilmMixOptions>,
        cancel: &CancellationToken,
        progress: Arc<dyn Fn(f32) + Send + Sync>,
    ) -> Result<PathBuf, MediaProbeError> {
        if segments.is_empty() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "assembled film has no renderable segments".into(),
            });
        }
        if cancel.is_cancelled() {
            return Err(MediaProbeError::Cancelled);
        }
        let mut resolved = Vec::with_capacity(segments.len());
        for segment in segments {
            if cancel.is_cancelled() {
                return Err(MediaProbeError::Cancelled);
            }
            resolved.push(self.resolve_segment_audio(segment));
        }
        if cancel.is_cancelled() {
            return Err(MediaProbeError::Cancelled);
        }
        let total_ms = resolved
            .iter()
            .map(ConcatSegment::effective_duration_ms)
            .fold(0u64, u64::saturating_add);
        let args = build_assembled_film_ffmpeg_args_with_mix(
            &resolved,
            width,
            height,
            fps,
            output_path,
            profile,
            mix,
        );
        let preview = matches!(profile, AssembledFilmProfile::Preview);
        let started = Instant::now();
        let existed_before = output_path.exists();
        let mut child = Command::new(&self.ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(if preview {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                logging::warn!(
                    operation = "render_assembled_film",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_assembled_film_failed"
                );
                MediaProbeError::IoFailure(error.to_string())
            })?;
        let reader = child
            .stderr
            .take()
            .map(|pipe| thread::spawn(move || read_bounded(pipe, MAX_STDERR_BYTES)));
        let progress_reader = if preview {
            let progress = progress.clone();
            child
                .stdout
                .take()
                .map(|pipe| thread::spawn(move || read_render_progress(pipe, total_ms, progress)))
        } else {
            None
        };
        let wait_result = wait_for_render(&mut child, cancel, started);
        let stderr_bytes = match reader {
            Some(reader) => match reader.join() {
                Ok(bytes) => bytes,
                Err(_) => {
                    logging::debug!(
                        state = "degraded",
                        "assembled film stderr reader terminated unexpectedly"
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        if let Some(reader) = progress_reader
            && reader.join().is_err()
        {
            logging::debug!(
                state = "degraded",
                "assembled film progress reader terminated unexpectedly"
            );
        }
        let status = match wait_result {
            Ok(status) => status,
            Err(error) => {
                if !existed_before {
                    remove_partial_output(output_path);
                }
                if !matches!(error, MediaProbeError::Cancelled) {
                    logging::warn!(
                        operation = "render_assembled_film",
                        error.code = "media.encode_failed",
                        duration_ms = started.elapsed().as_millis() as u64,
                        "media.render_assembled_film_failed"
                    );
                }
                return Err(error);
            }
        };
        if !status.success() {
            if !existed_before {
                remove_partial_output(output_path);
            }
            logging::warn!(
                operation = "render_assembled_film",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_assembled_film_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
            });
        }
        let metadata = match std::fs::metadata(output_path) {
            Ok(metadata) => metadata,
            Err(error) => {
                if !existed_before {
                    remove_partial_output(output_path);
                }
                logging::warn!(
                    operation = "render_assembled_film",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_assembled_film_failed"
                );
                return Err(MediaProbeError::IoFailure(error.to_string()));
            }
        };
        if metadata.len() == 0 {
            if !existed_before {
                remove_partial_output(output_path);
            }
            logging::warn!(
                operation = "render_assembled_film",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_assembled_film_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "assembled film render produced an empty file".into(),
            });
        }
        logging::info!(
            operation = "render_assembled_film",
            count = segments.len() as u64,
            bytes = metadata.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "media.render_assembled_film_completed"
        );
        if preview {
            progress(1.0);
        }
        Ok(output_path.to_path_buf())
    }

    fn resolve_segment_audio(&self, segment: &ConcatSegment) -> ConcatSegment {
        match segment.audio {
            ConcatAudio::Silence => segment.clone(),
            ConcatAudio::Source => match self.has_audio_stream(&segment.visual_path) {
                Ok(true) => segment.clone(),
                Ok(false) => segment_with_audio(segment, ConcatAudio::Silence),
                Err(error) => {
                    logging::debug!(
                        state = "degraded",
                        reason = %error,
                        "assembled film source audio probe failed"
                    );
                    segment_with_audio(segment, ConcatAudio::Silence)
                }
            },
        }
    }
}

pub fn build_assembled_film_ffmpeg_args(
    segments: &[ConcatSegment],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
    profile: AssembledFilmProfile,
) -> Vec<OsString> {
    build_assembled_film_ffmpeg_args_with_mix(
        segments,
        width,
        height,
        fps,
        output_path,
        profile,
        None,
    )
}

pub fn build_assembled_film_ffmpeg_args_with_mix(
    segments: &[ConcatSegment],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
    profile: AssembledFilmProfile,
    mix: Option<&AssembledFilmMixOptions>,
) -> Vec<OsString> {
    let preview = matches!(profile, AssembledFilmProfile::Preview);
    let mut args: Vec<OsString> = vec![
        OsString::from("-hide_banner"),
        OsString::from("-nostdin"),
        OsString::from("-nostats"),
        OsString::from("-loglevel"),
        OsString::from("error"),
        OsString::from("-n"),
    ];
    if preview {
        args.extend([OsString::from("-progress"), OsString::from("pipe:1")]);
    }
    let (safe_width, safe_height) = match profile {
        AssembledFilmProfile::Export => (
            (width.max(2).saturating_add(1)) & !1,
            (height.max(2).saturating_add(1)) & !1,
        ),
        AssembledFilmProfile::Preview => preview_dimensions(width, height),
    };
    let safe_fps = fps.max(1);
    let mut audio_inputs: Vec<Option<usize>> = Vec::with_capacity(segments.len());

    for (index, segment) in segments.iter().enumerate() {
        args.extend([
            OsString::from("-protocol_whitelist"),
            OsString::from("file"),
            OsString::from("-i"),
            segment.visual_path.as_os_str().to_os_string(),
        ]);
        match segment.audio {
            ConcatAudio::Source => audio_inputs.push(Some(index)),
            ConcatAudio::Silence => audio_inputs.push(None),
        }
    }

    if !segments.is_empty() {
        let overlays = mix
            .iter()
            .flat_map(|mix| &mix.overlays)
            .filter(|clip| clip.effective_duration_ms() > 0)
            .collect::<Vec<_>>();
        for clip in &overlays {
            args.extend([
                OsString::from("-protocol_whitelist"),
                OsString::from("file"),
                OsString::from("-i"),
                clip.path.as_os_str().to_os_string(),
            ]);
        }
        let burned_subtitles = mix
            .filter(|_| !preview)
            .and_then(|mix| mix.burn_subtitles_srt.as_deref());
        let mut filter_parts = Vec::with_capacity(segments.len() * 2 + 2);
        let mut concat_inputs = String::new();
        for (index, segment) in segments.iter().enumerate() {
            let start_s = trim_boundary_seconds(segment.trim_start_ms);
            let end_s = trim_boundary_seconds(segment.picture_end_ms());
            let frame_count = segment.frame_count(safe_fps);
            filter_parts.push(format!(
                "[{index}:v]tpad=stop_mode=clone:stop_duration={end_s:.4},trim=start={start_s:.4}:end={end_s:.4},tpad=stop_mode=clone:stop_duration={end_s:.4},setpts=PTS-STARTPTS,fps={safe_fps},scale={safe_width}:{safe_height}:force_original_aspect_ratio=decrease,pad={safe_width}:{safe_height}:(ow-iw)/2:(oh-ih)/2,trim=end_frame={frame_count},setsar=1[v{index}]"
            ));
            concat_inputs.push_str(&format!("[v{index}]"));
        }
        let picture_label = if burned_subtitles.is_some() {
            "vcat"
        } else {
            "vout"
        };
        filter_parts.push(format!(
            "{concat_inputs}concat=n={}:v=1:a=0[{picture_label}]",
            segments.len()
        ));
        if let Some(path) = burned_subtitles {
            filter_parts.push(format!("[vcat]{}[vout]", subtitles_filter(path)));
        }

        let mut audio_concat_inputs = String::new();
        for (index, input) in audio_inputs.iter().enumerate() {
            let segment = &segments[index];
            let start_s = trim_boundary_seconds(segment.trim_start_ms);
            let end_s = trim_boundary_seconds(segment.end_ms());
            let duration_s = segment.frame_count(safe_fps) as f64 / f64::from(safe_fps);
            match input {
                Some(input) => filter_parts.push(format!(
                    "[{input}:a]apad=whole_dur={end_s:.4},atrim=start={start_s:.4}:end={end_s:.4},asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,apad=whole_dur={duration_s:.3},atrim=duration={duration_s:.3}[a{index}]"
                )),
                None => filter_parts.push(format!(
                    "aevalsrc=0|0:d={duration_s:.3}:s=48000:c=stereo,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[a{index}]"
                )),
            }
            audio_concat_inputs.push_str(&format!("[a{index}]"));
        }
        let audio_label = if mix.is_some() { "asrc_raw" } else { "aout" };
        filter_parts.push(format!(
            "{audio_concat_inputs}concat=n={}:v=0:a=1[{audio_label}]",
            segments.len()
        ));
        if let Some(mix) = mix {
            let film_frames = segments
                .iter()
                .map(|segment| segment.frame_count(safe_fps))
                .fold(0u64, u64::saturating_add);
            filter_parts.extend(film_mix_filters(
                mix,
                &overlays,
                segments.len(),
                film_frames as f64 / f64::from(safe_fps),
            ));
        }

        args.extend([
            OsString::from("-filter_complex"),
            OsString::from(filter_parts.join(";")),
        ]);
        args.extend([OsString::from("-map"), OsString::from("[vout]")]);
        args.extend([OsString::from("-map"), OsString::from("[aout]")]);
        match profile {
            AssembledFilmProfile::Export => args.extend([
                OsString::from("-c:v"),
                OsString::from("libx264"),
                OsString::from("-pix_fmt"),
                OsString::from("yuv420p"),
                OsString::from("-c:a"),
                OsString::from("aac"),
                OsString::from("-b:a"),
                OsString::from("192k"),
            ]),
            AssembledFilmProfile::Preview => args.extend([
                OsString::from("-c:v"),
                OsString::from("libx264"),
                OsString::from("-preset"),
                OsString::from("ultrafast"),
                OsString::from("-crf"),
                OsString::from("28"),
                OsString::from("-pix_fmt"),
                OsString::from("yuv420p"),
                OsString::from("-c:a"),
                OsString::from("aac"),
                OsString::from("-b:a"),
                OsString::from("128k"),
                OsString::from("-movflags"),
                OsString::from("+faststart"),
            ]),
        }
    }
    args.push(output_path.as_os_str().to_os_string());

    args
}

fn film_mix_filters(
    mix: &AssembledFilmMixOptions,
    overlays: &[&AudioOverlayClip],
    first_input: usize,
    film_seconds: f64,
) -> Vec<String> {
    let source_volume = if mix.source_muted {
        "volume=0".to_owned()
    } else {
        format!("volume={:.1}dB", mix.source_gain_db)
    };
    let mut filters = vec![format!("[asrc_raw]{source_volume}[asrc]")];
    filters.extend(
        overlays
            .iter()
            .enumerate()
            .map(|(index, clip)| clip.filter(first_input + index, index)),
    );
    let has_dialogue =
        push_overlay_bus(&mut filters, overlays, AudioMixTrackRole::Dialogue, "adlg");
    let has_effects = push_overlay_bus(&mut filters, overlays, AudioMixTrackRole::Sfx, "asfx");
    let has_music = push_overlay_bus(&mut filters, overlays, AudioMixTrackRole::Bgm, "abgm");

    let ducking_db = mix
        .bgm_ducking_db
        .filter(|ducking_db| has_dialogue && has_music && *ducking_db < 0.0);
    if let Some(ducking_db) = ducking_db {
        let wet = 1.0 - 10f32.powf(ducking_db / 20.0);
        filters.push("[adlg]asplit=2[adlg_mix][adlg_key]".to_owned());
        filters.push("[adlg_key]apad[adlg_sc]".to_owned());
        filters.push(format!(
            "[abgm][adlg_sc]sidechaincompress=threshold=0.003:ratio=20:attack=20:release=300:mix={wet:.4}[abgm_ducked]"
        ));
    }
    let mut buses = vec!["[asrc]"];
    if has_dialogue {
        buses.push(if ducking_db.is_some() {
            "[adlg_mix]"
        } else {
            "[adlg]"
        });
    }
    if has_effects {
        buses.push("[asfx]");
    }
    if has_music {
        buses.push(if ducking_db.is_some() {
            "[abgm_ducked]"
        } else {
            "[abgm]"
        });
    }
    let mut master = if buses.len() == 1 {
        "[asrc]anull".to_owned()
    } else {
        format!(
            "{}amix=inputs={}:normalize=0:duration=first",
            buses.concat(),
            buses.len()
        )
    };
    if let Some(target_lufs) = mix.target_lufs {
        master.push_str(&format!(
            ",loudnorm=I={target_lufs:.1}:TP=-1.5:LRA=11,aresample=48000,atrim=duration={film_seconds:.3}"
        ));
    }
    filters.push(format!("{master}[aout]"));
    filters
}

fn push_overlay_bus(
    filters: &mut Vec<String>,
    overlays: &[&AudioOverlayClip],
    role: AudioMixTrackRole,
    label: &str,
) -> bool {
    let inputs = overlays
        .iter()
        .enumerate()
        .filter(|(_, clip)| clip.role == role)
        .map(|(index, _)| format!("[o{index}]"))
        .collect::<Vec<_>>();
    if inputs.is_empty() {
        return false;
    }
    filters.push(format!(
        "{}amix=inputs={}:normalize=0[{label}]",
        inputs.concat(),
        inputs.len()
    ));
    true
}

fn subtitles_filter(path: &Path) -> String {
    let option = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace(':', "\\:");
    format!("subtitles='{}'", option.replace('\'', "'\\''"))
}

fn seconds(milliseconds: u64) -> f64 {
    milliseconds as f64 / 1000.0
}

fn trim_boundary_seconds(rounded_ms: u64) -> f64 {
    const MILLISECOND_ROUNDING: f64 = 0.5;
    (rounded_ms as f64 - MILLISECOND_ROUNDING).max(0.0) / 1000.0
}

fn preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = (1280.0 / f64::from(width))
        .min(720.0 / f64::from(height))
        .min(1.0);
    let even = |value: f64| -> u32 {
        let rounded = value.round().max(2.0) as u32;
        rounded + (rounded % 2)
    };
    (
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderProgressLine {
    Time(u64),
    End,
}

fn parse_render_progress_line(line: &str) -> Option<RenderProgressLine> {
    let (key, value) = line.trim().split_once('=')?;
    match key {
        "out_time_us" | "out_time_ms" => value
            .trim()
            .parse::<u64>()
            .ok()
            .map(RenderProgressLine::Time),
        "progress" if value.trim() == "end" => Some(RenderProgressLine::End),
        _ => None,
    }
}

fn read_render_progress(pipe: impl Read, total_ms: u64, progress: Arc<dyn Fn(f32) + Send + Sync>) {
    let total_us = total_ms.saturating_mul(1000).max(1);
    let mut last_fraction = -1.0f32;
    for line in BufReader::new(pipe).lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    reason = %error,
                    "assembled film progress read failed"
                );
                break;
            }
        };
        let fraction = match parse_render_progress_line(&line) {
            Some(RenderProgressLine::Time(time_us)) => {
                (time_us as f64 / total_us as f64).clamp(0.0, 1.0) as f32
            }
            Some(RenderProgressLine::End) => 1.0,
            None => continue,
        };
        if fraction > last_fraction {
            last_fraction = fraction;
            progress(fraction);
        }
    }
}

pub fn parse_drawtext_filter_support(output: &str) -> bool {
    output.lines().any(|line| {
        let mut tokens = line.split_whitespace();
        let first = tokens.next();
        let second = tokens.next();
        let third = tokens.next();
        first == Some("drawtext")
            || (second == Some("drawtext") && third.is_some_and(|token| token.contains("->")))
    })
}

pub fn build_title_card_ffmpeg_args(
    spec: &TitleCardSpec,
    mode: &TitleCardMode,
) -> Result<Vec<OsString>, MediaProbeError> {
    let duration = normalized_duration(spec.duration_seconds);
    let width = even_dimension(spec.width);
    let height = even_dimension(spec.height);
    let fps = normalized_fps(spec.fps);
    let background_color = normalized_hex_color(&spec.background_color)?;
    let text_color = normalized_hex_color(&spec.text_color)?;
    let fade_in = normalized_fade(spec.fade_in_seconds).min(duration);
    let fade_out = normalized_fade(spec.fade_out_seconds).min(duration);
    let text_fade_seconds = TITLE_CARD_TEXT_FADE_SECONDS.min(duration);
    let draw_text = !spec.text.trim().is_empty() && spec.layout != TitleCardLayout::None;
    if draw_text && spec.font_file.as_os_str().is_empty() {
        return Err(MediaProbeError::InvalidSpec(
            "a font file is required for overlay text".to_owned(),
        ));
    }
    let text_file = if draw_text {
        Some(spec.text_file.as_ref().ok_or_else(|| {
            MediaProbeError::InvalidSpec("a text file is required for overlay text".to_owned())
        })?)
    } else {
        None
    };
    if let Some(image) = &spec.background_image
        && image.as_os_str().is_empty()
    {
        return Err(MediaProbeError::InvalidSpec(
            "a background image path is required".to_owned(),
        ));
    }
    let background_ffmpeg = ffmpeg_color(&background_color);
    let text_ffmpeg = ffmpeg_color(&text_color);
    let total_frames = ((duration * f64::from(fps)).round() as u64).max(1);
    let mut args: Vec<OsString> = vec![
        OsString::from("-hide_banner"),
        OsString::from("-nostdin"),
        OsString::from("-nostats"),
        OsString::from("-loglevel"),
        OsString::from("error"),
        OsString::from("-n"),
    ];
    match &spec.background_image {
        Some(image) => {
            args.extend([
                OsString::from("-loop"),
                OsString::from("1"),
                OsString::from("-framerate"),
                OsString::from(fps.to_string()),
                OsString::from("-t"),
                OsString::from(format!("{duration:.3}")),
                OsString::from("-protocol_whitelist"),
                OsString::from("file"),
                OsString::from("-i"),
            ]);
            args.push(image.as_os_str().to_os_string());
        }
        None => {
            args.extend([
                OsString::from("-f"),
                OsString::from("lavfi"),
                OsString::from("-i"),
                OsString::from(format!(
                    "color=c={background_ffmpeg}:s={width}x{height}:r={fps}:d={duration:.3}"
                )),
            ]);
        }
    }
    let audio_mode = matches!(mode, TitleCardMode::Video { .. });
    if audio_mode {
        args.extend([
            OsString::from("-f"),
            OsString::from("lavfi"),
            OsString::from("-t"),
            OsString::from(format!("{duration:.3}")),
            OsString::from("-i"),
            OsString::from("anullsrc=r=48000:cl=stereo"),
        ]);
    }
    let mut video_filters = format!("[0:v]");
    match spec.fit {
        TitleCardFit::Cover => {
            video_filters.push_str(&format!(
                "scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height}"
            ));
        }
        TitleCardFit::Contain => {
            video_filters.push_str(&format!(
                "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color={background_ffmpeg}"
            ));
        }
    }
    video_filters.push_str(&format!(",setsar=1,fps={fps}"));
    match spec.motion {
        TitleCardMotion::Static => {}
        TitleCardMotion::PushIn => {
            video_filters.push_str(&format!(
                ",zoompan=z='1+{TITLE_CARD_MAX_ZOOM}*in/{total_frames}':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=1:s={width}x{height}:fps={fps}"
            ));
        }
        TitleCardMotion::PullOut => {
            video_filters.push_str(&format!(
                ",zoompan=z='{}-{TITLE_CARD_MAX_ZOOM}*in/{total_frames}':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=1:s={width}x{height}:fps={fps}",
                1.0 + TITLE_CARD_MAX_ZOOM
            ));
        }
        TitleCardMotion::PanLeft => {
            video_filters.push_str(&format!(
                ",zoompan=z='{}':x='(iw-iw/zoom)*(1-in/{total_frames})':y='(ih-ih/zoom)/2':d=1:s={width}x{height}:fps={fps}",
                1.0 + TITLE_CARD_MAX_ZOOM
            ));
        }
        TitleCardMotion::PanRight => {
            video_filters.push_str(&format!(
                ",zoompan=z='{}':x='(iw-iw/zoom)*in/{total_frames}':y='(ih-ih/zoom)/2':d=1:s={width}x{height}:fps={fps}",
                1.0 + TITLE_CARD_MAX_ZOOM
            ));
        }
    }
    match spec.look {
        TitleCardLook::None => {}
        TitleCardLook::Dim => video_filters.push_str(",eq=brightness=-0.18:contrast=0.82"),
        TitleCardLook::Mono => video_filters.push_str(",hue=s=0"),
        TitleCardLook::Sepia => video_filters
            .push_str(",colorchannelmixer=rr=0.393:rg=0.769:rb=0.189:gr=0.349:gg=0.686:gb=0.168:br=0.272:bg=0.534:bb=0.131"),
        TitleCardLook::Blur => video_filters.push_str(",gblur=sigma=12"),
    }
    if let Some(text_file) = text_file {
        video_filters.push_str(&format!(
            ",{}",
            drawtext_filter(
                spec,
                &text_ffmpeg,
                text_file,
                width,
                height,
                text_fade_seconds,
            )
        ));
    }
    if fade_in > 0.0 {
        video_filters.push_str(&format!(",fade=t=in:st=0:d={fade_in:.3}"));
    }
    if fade_out > 0.0 {
        let start = (duration - fade_out).max(0.0);
        video_filters.push_str(&format!(",fade=t=out:st={start:.3}:d={fade_out:.3}"));
    }
    video_filters.push_str("[vout]");
    let mut filter_parts = vec![video_filters];
    if audio_mode {
        let mut audio = format!("[1:a]atrim=duration={duration:.3},asetpts=PTS-STARTPTS");
        if fade_in > 0.0 {
            audio.push_str(&format!(",afade=t=in:st=0:d={fade_in:.3}"));
        }
        if fade_out > 0.0 {
            let start = (duration - fade_out).max(0.0);
            audio.push_str(&format!(",afade=t=out:st={start:.3}:d={fade_out:.3}"));
        }
        audio.push_str(",aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[aout]");
        filter_parts.push(audio);
    }
    args.extend([
        OsString::from("-filter_complex"),
        OsString::from(filter_parts.join(";")),
        OsString::from("-map"),
        OsString::from("[vout]"),
    ]);
    match mode {
        TitleCardMode::Video { .. } => {
            args.extend([
                OsString::from("-map"),
                OsString::from("[aout]"),
                OsString::from("-c:v"),
                OsString::from("libx264"),
                OsString::from("-preset"),
                OsString::from("veryfast"),
                OsString::from("-crf"),
                OsString::from("20"),
                OsString::from("-pix_fmt"),
                OsString::from("yuv420p"),
                OsString::from("-c:a"),
                OsString::from("aac"),
                OsString::from("-b:a"),
                OsString::from("128k"),
                OsString::from("-movflags"),
                OsString::from("+faststart"),
                OsString::from("-t"),
                OsString::from(format!("{duration:.3}")),
            ]);
        }
        TitleCardMode::Frame { at_seconds, .. } => {
            let at = clamped_frame_time(*at_seconds, duration, fps);
            args.extend([
                OsString::from("-an"),
                OsString::from("-ss"),
                OsString::from(format!("{at:.3}")),
                OsString::from("-frames:v"),
                OsString::from("1"),
                OsString::from("-c:v"),
                OsString::from("png"),
                OsString::from("-f"),
                OsString::from("image2"),
            ]);
        }
    }
    match mode {
        TitleCardMode::Video { output } | TitleCardMode::Frame { output, .. } => {
            args.push(output.as_os_str().to_os_string());
        }
    }
    Ok(args)
}

fn drawtext_filter(
    spec: &TitleCardSpec,
    text_color: &str,
    text_file: &Path,
    width: u32,
    height: u32,
    text_fade_seconds: f64,
) -> String {
    let margin = ((f64::from(height) * 0.05).round() as u32).max(2);
    let font_size = ((f64::from(height) * spec.font_size.height_fraction()).round() as u32).max(8);
    let line_spacing = (font_size / 4).max(0);
    let box_border = (font_size / 4).max(4);
    let mut options = vec![
        format!(
            "fontfile={}",
            escape_filter_value(&spec.font_file.to_string_lossy())
        ),
        format!(
            "textfile={}",
            escape_filter_value(&text_file.to_string_lossy())
        ),
        format!("fontcolor={text_color}"),
        format!("fontsize={font_size}"),
        format!("line_spacing={line_spacing}"),
    ];
    match spec.text_style {
        TitleCardTextStyle::Plain => {}
        TitleCardTextStyle::Shadow => {
            options.push("shadowcolor=black@0.6".to_owned());
            options.push(format!("shadowx={TITLE_CARD_TEXT_SHADOW_OFFSET}"));
            options.push(format!("shadowy={TITLE_CARD_TEXT_SHADOW_OFFSET}"));
        }
        TitleCardTextStyle::Box => {
            options.push("box=1".to_owned());
            options.push("boxcolor=black@0.45".to_owned());
            options.push(format!("boxborderw={box_border}"));
        }
    }
    let (x, y) = match spec.layout {
        TitleCardLayout::Center => ("(w-text_w)/2".to_owned(), "(h-text_h)/2".to_owned()),
        TitleCardLayout::LowerThird => ("(w-text_w)/2".to_owned(), format!("h-text_h-{margin}")),
        TitleCardLayout::TopLeft => (margin.to_string(), margin.to_string()),
        TitleCardLayout::BottomLeft => (margin.to_string(), format!("h-text_h-{margin}")),
        TitleCardLayout::None => (
            ((width / 2) as i64).to_string(),
            ((height / 2) as i64).to_string(),
        ),
    };
    options.push(format!("x={x}"));
    options.push(format!("y={y}"));
    if spec.text_fade {
        options.push(format!("alpha='min(t/{text_fade_seconds},1)'"));
    }
    format!("drawtext={}", options.join(":"))
}

fn escape_filter_value(value: &str) -> String {
    let mut option_escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' | '\'' | ':' => option_escaped.push('\\'),
            _ => {}
        }
        option_escaped.push(character);
    }
    let mut filter_escaped = String::with_capacity(option_escaped.len());
    for character in option_escaped.chars() {
        match character {
            '\\' | '\'' | '[' | ']' | ',' | ';' => filter_escaped.push('\\'),
            _ => {}
        }
        filter_escaped.push(character);
    }
    filter_escaped
}

fn normalized_duration(value: f64) -> f64 {
    if !value.is_finite() {
        return 5.0;
    }
    value.clamp(TITLE_CARD_DURATION_MIN, TITLE_CARD_DURATION_MAX)
}

fn normalized_fade(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, TITLE_CARD_FADE_MAX)
}

fn even_dimension(value: u32) -> u32 {
    let base = value.max(2);
    (base + 1) & !1
}

fn normalized_fps(value: u32) -> u32 {
    match value {
        24 | 25 | 30 => value,
        _ => 24,
    }
}

fn normalized_hex_color(value: &str) -> Result<String, MediaProbeError> {
    let bytes = value.as_bytes();
    if bytes.len() != 7
        || bytes[0] != b'#'
        || !bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(MediaProbeError::InvalidSpec(
            "colors must use #RRGGBB".to_owned(),
        ));
    }
    Ok(value.to_ascii_uppercase())
}

fn ffmpeg_color(normalized: &str) -> String {
    format!("0x{}", normalized.trim_start_matches('#'))
}

fn clamped_frame_time(at_seconds: f64, duration: f64, fps: u32) -> f64 {
    if !at_seconds.is_finite() {
        return 0.0;
    }
    let last_frame = (duration - 1.0 / f64::from(fps)).max(0.0);
    at_seconds.clamp(0.0, last_frame)
}

fn segment_with_audio(segment: &ConcatSegment, audio: ConcatAudio) -> ConcatSegment {
    ConcatSegment {
        audio,
        ..segment.clone()
    }
}

struct BoundedOutput {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn read_bounded(mut pipe: impl Read, limit: u64) -> Vec<u8> {
    let mut out = Vec::new();
    if let Err(error) = pipe.by_ref().take(limit).read_to_end(&mut out) {
        logging::debug!(
            state = "degraded",
            reason = %error,
            "media probe pipe read failed"
        );
        return out;
    }
    if let Err(error) = std::io::copy(&mut pipe, &mut std::io::sink()) {
        logging::debug!(
            state = "degraded",
            reason = %error,
            "media probe pipe drain failed"
        );
    }
    out
}

fn run_bounded_command(
    command: &mut Command,
    timeout: Duration,
    max_stdout: u64,
    max_stderr: u64,
) -> Result<BoundedOutput, MediaProbeError> {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| MediaProbeError::IoFailure(error.to_string()))?;
    let stdout_reader = child
        .stdout
        .take()
        .map(|pipe| thread::spawn(move || read_bounded(pipe, max_stdout)));
    let stderr_reader = child
        .stderr
        .take()
        .map(|pipe| thread::spawn(move || read_bounded(pipe, max_stderr)));
    let status_result = loop {
        if started.elapsed() > timeout {
            terminate_child(&mut child);
            break Err(MediaProbeError::TimedOut);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(RENDER_POLL_INTERVAL),
            Err(error) => {
                terminate_child(&mut child);
                break Err(MediaProbeError::IoFailure(error.to_string()));
            }
        }
    };
    let stdout = match stdout_reader {
        Some(reader) => match reader.join() {
            Ok(bytes) => bytes,
            Err(_) => {
                logging::debug!(
                    state = "degraded",
                    "media probe stdout reader terminated unexpectedly"
                );
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let stderr = match stderr_reader {
        Some(reader) => match reader.join() {
            Ok(bytes) => bytes,
            Err(_) => {
                logging::debug!(
                    state = "degraded",
                    "media probe stderr reader terminated unexpectedly"
                );
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let status = status_result?;
    Ok(BoundedOutput {
        status,
        stdout,
        stderr,
    })
}

fn remove_partial_output(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            logging::debug!(
                state = "degraded",
                reason = %error,
                "assembled film partial output cleanup failed"
            );
        }
    }
}

fn wait_for_render(
    child: &mut Child,
    cancel: &CancellationToken,
    started: Instant,
) -> Result<std::process::ExitStatus, MediaProbeError> {
    loop {
        if cancel.is_cancelled() {
            terminate_child(child);
            return Err(MediaProbeError::Cancelled);
        }
        if started.elapsed() > RENDER_MAX_RUNTIME {
            terminate_child(child);
            return Err(MediaProbeError::TimedOut);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(RENDER_POLL_INTERVAL),
            Err(error) => {
                terminate_child(child);
                return Err(MediaProbeError::IoFailure(error.to_string()));
            }
        }
    }
}

fn terminate_child(child: &mut Child) {
    match child.kill() {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {}
        Err(error) => {
            logging::debug!(
                state = "degraded",
                reason = %error,
                "assembled film render termination failed"
            );
        }
    }
    if let Err(error) = child.wait() {
        logging::debug!(
            state = "degraded",
            reason = %error,
            "assembled film render wait failed"
        );
    }
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    #[cfg(target_os = "macos")]
    {
        find_in(
            name,
            path,
            &[
                Path::new("/opt/homebrew/bin"),
                Path::new("/usr/local/bin"),
                Path::new("/opt/local/bin"),
            ],
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        find_in(name, path, &[])
    }
}

fn find_in(name: &str, path: Option<OsString>, fallbacks: &[&Path]) -> Option<PathBuf> {
    if let Some(path) = path {
        for directory in std::env::split_paths(&path) {
            if let Some(executable) = find_in_dir(name, &directory) {
                return Some(executable);
            }
        }
    }
    fallbacks
        .iter()
        .find_map(|directory| find_in_dir(name, directory))
}

fn find_in_dir(name: &str, directory: &Path) -> Option<PathBuf> {
    let candidate = directory.join(name);
    if is_executable(&candidate) {
        return Some(candidate);
    }
    #[cfg(windows)]
    {
        let exe = directory.join(format!("{name}.exe"));
        if is_executable(&exe) {
            return Some(exe);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video_segment(path: &str, duration_ms: u64, audio: ConcatAudio) -> ConcatSegment {
        ConcatSegment {
            visual_path: PathBuf::from(path),
            duration_ms,
            audio,
            trim_start_ms: 0,
            trim_end_ms: None,
        }
    }

    fn filter_graph(segments: &[ConcatSegment], profile: AssembledFilmProfile) -> String {
        let args = build_assembled_film_ffmpeg_args(
            segments,
            1280,
            720,
            24,
            Path::new("film.mp4"),
            profile,
        );
        let index = args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .expect("filter argument");
        args[index + 1].to_string_lossy().into_owned()
    }

    #[test]
    fn trimmed_segments_cut_video_and_audio_at_the_same_source_times() {
        let mut segment = video_segment("shot_01.mp4", 5000, ConcatAudio::Source);
        segment.trim_start_ms = 1000;
        segment.trim_end_ms = Some(3500);
        for profile in [AssembledFilmProfile::Export, AssembledFilmProfile::Preview] {
            let graph = filter_graph(std::slice::from_ref(&segment), profile);
            assert!(
                graph.contains("trim=start=0.9995:end=3.4995,tpad=stop_mode=clone:stop_duration=3.4995,setpts=PTS-STARTPTS,fps=24"),
                "{graph}"
            );
            assert!(graph.contains("trim=end_frame=60"), "{graph}");
            assert!(
                graph.contains(
                    "[0:a]apad=whole_dur=3.4995,atrim=start=0.9995:end=3.4995,asetpts=PTS-STARTPTS"
                ),
                "{graph}"
            );
            assert!(
                graph.contains("apad=whole_dur=2.500,atrim=duration=2.500"),
                "{graph}"
            );
        }
        segment.audio = ConcatAudio::Silence;
        assert!(
            filter_graph(&[segment], AssembledFilmProfile::Export)
                .contains("aevalsrc=0|0:d=2.500:s=48000:c=stereo")
        );
    }

    #[test]
    fn one_frame_head_trim_keeps_the_second_source_frame() {
        for fps in [24u32, 25, 30, 60] {
            let second_frame = 1.0 / f64::from(fps);
            let rounded_ms = (1000.0 * second_frame).round() as u64;
            let start = trim_boundary_seconds(rounded_ms);
            assert!(start > 0.0 && start <= second_frame, "{fps} fps");
        }
    }

    #[test]
    fn trims_past_the_last_picture_or_shorter_than_a_source_frame_keep_a_picture() {
        let mut segment = video_segment("shot_01.mp4", 5000, ConcatAudio::Source);
        segment.trim_start_ms = 4900;
        segment.trim_end_ms = Some(4942);
        let graph = filter_graph(&[segment], AssembledFilmProfile::Export);
        assert!(
            graph.starts_with(
                "[0:v]tpad=stop_mode=clone:stop_duration=4.9995,trim=start=4.8995:end=4.9995,"
            ),
            "{graph}"
        );
        assert!(graph.contains("trim=end_frame=1,"), "{graph}");
        assert!(
            graph.contains("[0:a]apad=whole_dur=4.9415,atrim=start=4.8995:end=4.9415,"),
            "{graph}"
        );
    }

    #[test]
    fn trim_end_never_extends_past_the_source() {
        let mut segment = video_segment("shot_01.mp4", 2000, ConcatAudio::Source);
        segment.trim_start_ms = 500;
        segment.trim_end_ms = Some(9000);
        assert_eq!(segment.end_ms(), 2000);
        assert_eq!(segment.effective_duration_ms(), 1500);
    }

    #[test]
    fn builds_assembled_film_command_with_normalized_video_and_audio() {
        let args = build_assembled_film_ffmpeg_args(
            &[
                video_segment("shot_01.mp4", 3000, ConcatAudio::Source),
                video_segment("shot_02.mp4", 2000, ConcatAudio::Silence),
            ],
            1920,
            1080,
            24,
            Path::new("film.mp4"),
            AssembledFilmProfile::Export,
        );
        assert_eq!(
            args.iter().filter(|arg| arg.to_str() == Some("-i")).count(),
            2
        );
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("concat=n=2:v=1:a=0[vout]"))
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str().is_some_and(|value| {
                value.contains("[0:a]apad=whole_dur=2.9995,atrim=start=0.0000:end=2.9995")
            })
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str().is_some_and(|value| {
                value.contains("aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo")
            })
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("aevalsrc=0|0:d=2.000:s=48000:c=stereo"))
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("concat=n=2:v=0:a=1[aout]"))
        }));
        assert!(args.iter().any(|arg| arg == "aac"));
    }

    #[test]
    fn preview_args_use_low_resolution_fast_profile_and_progress_pipe() {
        let args = build_assembled_film_ffmpeg_args(
            &[
                video_segment("shot_01.mp4", 3000, ConcatAudio::Source),
                video_segment("shot_02.mp4", 2000, ConcatAudio::Silence),
            ],
            1920,
            1080,
            24,
            Path::new("preview.mp4"),
            AssembledFilmProfile::Preview,
        );
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("scale=1280:720"))
        }));
        for expected in [
            "-progress",
            "pipe:1",
            "-preset",
            "ultrafast",
            "-crf",
            "28",
            "-b:a",
            "128k",
            "-movflags",
            "+faststart",
        ] {
            assert!(
                args.iter().any(|arg| arg == expected),
                "missing preview argument {expected}"
            );
        }
        assert!(!args.iter().any(|arg| arg == "192k"));
    }

    #[test]
    fn preview_dimensions_fit_within_720p_keep_aspect_and_stay_even() {
        assert_eq!(preview_dimensions(1920, 1080), (1280, 720));
        assert_eq!(preview_dimensions(1080, 1920), (406, 720));
        assert_eq!(preview_dimensions(640, 360), (640, 360));
        let (width, height) = preview_dimensions(1081, 721);
        assert!(width <= 1280 && height <= 720);
        assert_eq!(width % 2, 0);
        assert_eq!(height % 2, 0);
    }

    #[test]
    fn parses_ffmpeg_progress_time_lines_in_microseconds() {
        assert_eq!(
            parse_render_progress_line("out_time_us=1500000"),
            Some(RenderProgressLine::Time(1_500_000))
        );
        assert_eq!(
            parse_render_progress_line("out_time_ms=750000"),
            Some(RenderProgressLine::Time(750_000))
        );
        assert_eq!(parse_render_progress_line("out_time_us=N/A"), None);
        assert_eq!(
            parse_render_progress_line("progress=end"),
            Some(RenderProgressLine::End)
        );
        assert_eq!(parse_render_progress_line("progress=continue"), None);
        assert_eq!(parse_render_progress_line("frame=42"), None);
    }

    #[test]
    fn preview_progress_reaches_completion_on_end_line() {
        let reported = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = reported.clone();
        let progress: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |fraction| {
            recorder
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(fraction);
        });
        read_render_progress(
            b"out_time_us=500000\nprogress=continue\nprogress=end\n".as_slice(),
            1000,
            progress,
        );
        let reported = reported
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        assert_eq!(reported.first().copied(), Some(0.5));
        assert_eq!(reported.last().copied(), Some(1.0));
    }

    #[cfg(unix)]
    #[test]
    fn cancelled_preview_render_stops_the_child_and_removes_partial_output() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("tempdir");
        let script = temp.path().join("fake-ffmpeg.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nfor arg in \"$@\"; do out=\"$arg\"; done\nprintf 'out_time_us=500000\\nprogress=continue\\n'\nprintf 'partial' > \"$out\"\nexec sleep 30\n",
        )
        .expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("permissions");
        let output = temp.path().join("preview.mp4");
        let cancel = CancellationToken::new();
        let cancel_thread = cancel.clone();
        let renderer = FfmpegRenderer::new(script, temp.path().join("missing-ffprobe"));
        let output_thread = output.clone();
        let render = thread::spawn(move || {
            renderer.render_assembled_film(
                &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
                1280,
                720,
                24,
                &output_thread,
                AssembledFilmProfile::Preview,
                &cancel_thread,
                Arc::new(|_: f32| {}),
            )
        });
        let started = Instant::now();
        while !output.exists() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(output.exists(), "fake ffmpeg did not create partial output");
        thread::sleep(Duration::from_millis(100));
        cancel.cancel();
        let result = render.join().expect("render thread");
        assert_eq!(
            result.expect_err("cancelled render"),
            MediaProbeError::Cancelled
        );
        assert!(!output.exists());
    }

    #[test]
    fn export_args_match_the_expected_command() {
        let args = build_assembled_film_ffmpeg_args(
            &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
            1280,
            720,
            24,
            Path::new("out.mp4"),
            AssembledFilmProfile::Export,
        );
        let expected = vec![
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "error",
            "-n",
            "-protocol_whitelist",
            "file",
            "-i",
            "shot_01.mp4",
            "-filter_complex",
            "[0:v]tpad=stop_mode=clone:stop_duration=0.9995,trim=start=0.0000:end=0.9995,tpad=stop_mode=clone:stop_duration=0.9995,setpts=PTS-STARTPTS,fps=24,scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,trim=end_frame=24,setsar=1[v0];[v0]concat=n=1:v=1:a=0[vout];aevalsrc=0|0:d=1.000:s=48000:c=stereo,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[a0];[a0]concat=n=1:v=0:a=1[aout]",
            "-map",
            "[vout]",
            "-map",
            "[aout]",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "out.mp4",
        ];
        assert_eq!(
            args,
            expected.into_iter().map(OsString::from).collect::<Vec<_>>()
        );
    }

    fn mix_graph(mix: Option<&AssembledFilmMixOptions>, profile: AssembledFilmProfile) -> String {
        let args = build_assembled_film_ffmpeg_args_with_mix(
            &[video_segment("shot_01.mp4", 4000, ConcatAudio::Silence)],
            1280,
            720,
            24,
            Path::new("out.mp4"),
            profile,
            mix,
        );
        let index = args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .expect("filter argument");
        args[index + 1].to_string_lossy().into_owned()
    }

    fn overlay(path: &str, role: AudioMixTrackRole, start_ms: u64) -> AudioOverlayClip {
        AudioOverlayClip {
            path: PathBuf::from(path),
            role,
            start_ms,
            duration_ms: 1500,
            ..Default::default()
        }
    }

    const SILENT_SOURCE: &str = "aevalsrc=0|0:d=4.000:s=48000:c=stereo,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[a0];[a0]concat=n=1:v=0:a=1";

    #[test]
    fn source_only_film_keeps_the_graph_without_a_mix() {
        let segments = [video_segment("shot_01.mp4", 4000, ConcatAudio::Silence)];
        for profile in [AssembledFilmProfile::Export, AssembledFilmProfile::Preview] {
            let graph = mix_graph(None, profile);
            assert_eq!(graph, filter_graph(&segments, profile));
            assert!(
                graph.ends_with(&format!("concat=n=1:v=1:a=0[vout];{SILENT_SOURCE}[aout]")),
                "{graph}"
            );
        }
    }

    #[test]
    fn four_track_mix_ducks_music_under_dialogue_and_normalizes_loudness() {
        let mut dialogue = overlay("voice.wav", AudioMixTrackRole::Dialogue, 500);
        dialogue.trim_start_ms = 100;
        dialogue.trim_end_ms = Some(1300);
        dialogue.fade_in_ms = 200;
        dialogue.fade_out_ms = 300;
        let mut music = overlay("music.mp3", AudioMixTrackRole::Bgm, 0);
        music.gain_db = -6.0;
        let mix = AssembledFilmMixOptions {
            source_gain_db: -3.0,
            overlays: vec![
                dialogue,
                overlay("empty.wav", AudioMixTrackRole::Sfx, 0),
                overlay("door.wav", AudioMixTrackRole::Sfx, 1000),
                music,
            ],
            bgm_ducking_db: Some(-12.0),
            target_lufs: Some(-14.0),
            ..Default::default()
        };
        let mut skipped = mix.clone();
        skipped.overlays[1].duration_ms = 0;
        let graph = mix_graph(Some(&skipped), AssembledFilmProfile::Export);
        let expected = format!(
            "{SILENT_SOURCE}[asrc_raw];[asrc_raw]volume=-3.0dB[asrc];\
             [1:a]atrim=start=0.100:end=1.300,asetpts=PTS-STARTPTS,{MIX_AUDIO_FORMAT},volume=0.0dB,afade=t=in:st=0:d=0.200,afade=t=out:st=0.900:d=0.300,adelay=500|500[o0];\
             [2:a]atrim=start=0.000:end=1.500,asetpts=PTS-STARTPTS,{MIX_AUDIO_FORMAT},volume=0.0dB,adelay=1000|1000[o1];\
             [3:a]atrim=start=0.000:end=1.500,asetpts=PTS-STARTPTS,{MIX_AUDIO_FORMAT},volume=-6.0dB,adelay=0|0[o2];\
             [o0]amix=inputs=1:normalize=0[adlg];\
             [o1]amix=inputs=1:normalize=0[asfx];\
             [o2]amix=inputs=1:normalize=0[abgm];\
             [adlg]asplit=2[adlg_mix][adlg_key];[adlg_key]apad[adlg_sc];\
             [abgm][adlg_sc]sidechaincompress=threshold=0.003:ratio=20:attack=20:release=300:mix=0.7488[abgm_ducked];\
             [asrc][adlg_mix][asfx][abgm_ducked]amix=inputs=4:normalize=0:duration=first,loudnorm=I=-14.0:TP=-1.5:LRA=11,aresample=48000,atrim=duration=4.000[aout]"
        );
        assert!(graph.ends_with(&expected), "{graph}");
        let grouped = mix_graph(Some(&mix), AssembledFilmProfile::Export);
        assert!(
            grouped.contains("[o1][o2]amix=inputs=2:normalize=0[asfx]"),
            "{grouped}"
        );
    }

    #[test]
    fn overlay_inputs_follow_the_video_inputs_before_the_filter_graph() {
        let mix = AssembledFilmMixOptions {
            overlays: vec![overlay("voice.wav", AudioMixTrackRole::Dialogue, 0)],
            ..Default::default()
        };
        let args = build_assembled_film_ffmpeg_args_with_mix(
            &[video_segment("shot_01.mp4", 4000, ConcatAudio::Silence)],
            1280,
            720,
            24,
            Path::new("out.mp4"),
            AssembledFilmProfile::Export,
            Some(&mix),
        );
        let expected = [
            "-i",
            "shot_01.mp4",
            "-protocol_whitelist",
            "file",
            "-i",
            "voice.wav",
            "-filter_complex",
        ]
        .map(OsString::from);
        assert!(
            args.windows(expected.len())
                .any(|window| window == expected)
        );
    }

    #[test]
    fn burned_subtitles_escape_the_path_and_stay_out_of_previews() {
        let mix = AssembledFilmMixOptions {
            burn_subtitles_srt: Some(PathBuf::from("/tmp/we'ird, [d]:x;y/s.srt")),
            ..Default::default()
        };
        let graph = mix_graph(Some(&mix), AssembledFilmProfile::Export);
        assert!(
            graph.contains(
                r"concat=n=1:v=1:a=0[vcat];[vcat]subtitles='/tmp/we\'\''ird, [d]\:x;y/s.srt'[vout];"
            ),
            "{graph}"
        );
        assert_eq!(
            subtitles_filter(Path::new(r"C:\film\s.srt")),
            r"subtitles='C\:\\film\\s.srt'"
        );
        let preview = mix_graph(Some(&mix), AssembledFilmProfile::Preview);
        assert!(!preview.contains("subtitles="), "{preview}");
        assert!(preview.contains("a=0[vout];"), "{preview}");
    }

    #[test]
    fn muted_source_keeps_timing_under_standalone_dialogue() {
        let mix = AssembledFilmMixOptions {
            source_gain_db: 3.0,
            source_muted: true,
            overlays: vec![overlay("voice.wav", AudioMixTrackRole::Dialogue, 250)],
            bgm_ducking_db: Some(-12.0),
            ..Default::default()
        };
        let graph = mix_graph(Some(&mix), AssembledFilmProfile::Export);
        assert!(
            graph.ends_with(&format!(
                "{SILENT_SOURCE}[asrc_raw];[asrc_raw]volume=0[asrc];\
                 [1:a]atrim=start=0.000:end=1.500,asetpts=PTS-STARTPTS,{MIX_AUDIO_FORMAT},volume=0.0dB,adelay=250|250[o0];\
                 [o0]amix=inputs=1:normalize=0[adlg];\
                 [asrc][adlg]amix=inputs=2:normalize=0:duration=first[aout]"
            )),
            "{graph}"
        );
    }

    #[test]
    fn source_audio_uses_the_video_input_instead_of_an_extra_audio_input() {
        let args = build_assembled_film_ffmpeg_args(
            &[
                video_segment("shot_01.mp4", 2000, ConcatAudio::Source),
                video_segment("shot_02.mp4", 1000, ConcatAudio::Source),
            ],
            1280,
            720,
            24,
            Path::new("out.mp4"),
            AssembledFilmProfile::Export,
        );
        assert!(args.iter().any(|arg| {
            arg.to_str().is_some_and(|value| {
                value.contains("[0:a]apad=whole_dur=1.9995,atrim=start=0.0000:end=1.9995")
            })
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str().is_some_and(|value| {
                value.contains("[1:a]apad=whole_dur=0.9995,atrim=start=0.0000:end=0.9995")
            })
        }));
        assert_eq!(
            args.iter().filter(|arg| arg.to_str() == Some("-i")).count(),
            2
        );
    }

    #[test]
    fn rounds_odd_dimensions_to_even_for_yuv420p() {
        let args = build_assembled_film_ffmpeg_args(
            &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
            1081,
            721,
            24,
            Path::new("out.mp4"),
            AssembledFilmProfile::Export,
        );
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("scale=1082:722"))
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("tpad=stop_mode=clone"))
        }));
    }

    #[test]
    fn cancelled_render_stops_before_spawning_ffmpeg() {
        let renderer = FfmpegRenderer::new(
            PathBuf::from("missing-ffmpeg"),
            PathBuf::from("missing-ffprobe"),
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = renderer
            .render_assembled_film(
                &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
                1280,
                720,
                24,
                Path::new("out.mp4"),
                AssembledFilmProfile::Export,
                &cancel,
                Arc::new(|_: f32| {}),
            )
            .expect_err("cancelled render");
        assert_eq!(error, MediaProbeError::Cancelled);
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_utf8_paths_in_ffmpeg_args() {
        use std::os::unix::ffi::OsStringExt;

        let raw_visual = PathBuf::from(OsString::from_vec(b"shot_\xff.mp4".to_vec()));
        let raw_output = PathBuf::from(OsString::from_vec(b"out_\xfe.mp4".to_vec()));
        let args = build_assembled_film_ffmpeg_args(
            &[ConcatSegment {
                visual_path: raw_visual.clone(),
                duration_ms: 1000,
                audio: ConcatAudio::Silence,
                trim_start_ms: 0,
                trim_end_ms: None,
            }],
            1280,
            720,
            24,
            &raw_output,
            AssembledFilmProfile::Export,
        );
        assert!(args.iter().any(|arg| arg == raw_visual.as_os_str()));
        assert_eq!(
            args.last().map(OsString::as_os_str),
            Some(raw_output.as_os_str())
        );
    }

    #[cfg(unix)]
    #[test]
    fn finds_executables_in_fallback_directories() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("tempdir");
        let empty = temp.path().join("empty");
        let path_dir = temp.path().join("path");
        let fallback = temp.path().join("fallback");
        for directory in [empty.as_path(), path_dir.as_path(), fallback.as_path()] {
            std::fs::create_dir_all(directory).expect("directory");
        }
        let fallback_executable = fallback.join("ffmpeg");
        std::fs::write(&fallback_executable, b"").expect("write");
        std::fs::set_permissions(&fallback_executable, std::fs::Permissions::from_mode(0o755))
            .expect("permissions");
        let fallbacks = [fallback.as_path()];

        assert_eq!(
            find_in("ffmpeg", None, &fallbacks),
            Some(fallback_executable.clone())
        );

        let empty_path = std::env::join_paths([empty.as_path()]).expect("path");
        assert_eq!(
            find_in("ffmpeg", Some(empty_path), &fallbacks),
            Some(fallback_executable.clone())
        );

        let path_executable = path_dir.join("ffmpeg");
        std::fs::write(&path_executable, b"").expect("write");
        std::fs::set_permissions(&path_executable, std::fs::Permissions::from_mode(0o755))
            .expect("permissions");
        let path = std::env::join_paths([path_dir.as_path()]).expect("path");
        assert_eq!(
            find_in("ffmpeg", Some(path), &fallbacks),
            Some(path_executable)
        );
    }
    fn title_card_args(spec: &TitleCardSpec, mode: TitleCardMode) -> Vec<String> {
        build_title_card_ffmpeg_args(spec, &mode)
            .expect("valid title card args")
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn filter_arg(args: &[String]) -> String {
        args.iter()
            .filter_map(|arg| {
                if arg.contains("[vout]") {
                    Some(arg.as_str())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn title_card_color_background_center_text_args() {
        let spec = TitleCardSpec {
            text: "STOP THE PRESSES".to_owned(),
            text_file: Some(PathBuf::from("/tmp/title-text.txt")),
            duration_seconds: 5.0,
            width: 1920,
            height: 1080,
            fps: 24,
            background_image: None,
            background_color: "#000000".to_owned(),
            layout: TitleCardLayout::Center,
            font_size: TitleCardFontSize::Large,
            text_color: "#FFFFFF".to_owned(),
            text_style: TitleCardTextStyle::Shadow,
            fit: TitleCardFit::Cover,
            motion: TitleCardMotion::Static,
            look: TitleCardLook::None,
            fade_in_seconds: 0.5,
            fade_out_seconds: 0.5,
            text_fade: true,
            font_file: PathBuf::from("/tmp/font.ttc"),
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(
            args.iter()
                .any(|arg| arg.contains("color=c=0x000000:s=1920x1080:r=24:d=5.000"))
        );
        assert!(
            args.iter()
                .any(|arg| arg.contains("anullsrc=r=48000:cl=stereo"))
        );
        let filter = filter_arg(&args);
        assert!(filter.contains("drawtext=fontfile=/tmp/font.ttc:textfile=/tmp/title-text.txt"));
        assert!(filter.contains("fontcolor=0xFFFFFF"));
        assert!(filter.contains("fontsize=92"));
        assert!(filter.contains("shadowcolor=black@0.6"));
        assert!(filter.contains("x=(w-text_w)/2:y=(h-text_h)/2"));
        assert!(filter.contains("alpha='min(t/0.6,1)'"));
        assert!(filter.contains("fade=t=in:st=0:d=0.500"));
        assert!(filter.contains("fade=t=out:st=4.500:d=0.500"));
        assert!(filter.contains("afade=t=in:st=0:d=0.500"));
        assert!(filter.contains("afade=t=out:st=4.500:d=0.500"));
        assert!(!args.iter().any(|arg| arg.contains("STOP THE PRESSES")));
        assert!(args.iter().any(|arg| arg == "libx264"));
        assert!(args.iter().any(|arg| arg == "veryfast"));
        assert!(args.iter().any(|arg| arg == "20"));
        assert!(args.iter().any(|arg| arg == "yuv420p"));
        assert!(args.iter().any(|arg| arg == "aac"));
        assert!(args.iter().any(|arg| arg == "128k"));
        assert!(args.iter().any(|arg| arg == "+faststart"));
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn title_card_image_cover_push_in_sepia_box_text_args() {
        let spec = TitleCardSpec {
            text: "CHAPTER ONE".to_owned(),
            text_file: Some(PathBuf::from("/tmp/card-text.txt")),
            duration_seconds: 6.0,
            width: 1080,
            height: 1920,
            fps: 30,
            background_image: Some(PathBuf::from("/tmp/bg.png")),
            background_color: "#112233".to_owned(),
            layout: TitleCardLayout::LowerThird,
            font_size: TitleCardFontSize::XLarge,
            text_color: "#FF00AA".to_owned(),
            text_style: TitleCardTextStyle::Box,
            fit: TitleCardFit::Cover,
            motion: TitleCardMotion::PushIn,
            look: TitleCardLook::Sepia,
            fade_in_seconds: 0.0,
            fade_out_seconds: 0.0,
            text_fade: false,
            font_file: PathBuf::from("/tmp/font.ttf"),
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(args.iter().any(|arg| arg == "-loop"));
        assert!(args.iter().any(|arg| arg == "/tmp/bg.png"));
        let filter = filter_arg(&args);
        assert!(
            filter.contains("scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920")
        );
        assert!(filter.contains("zoompan=z='1+0.12*in/180'"));
        assert!(filter.contains("d=1:s=1080x1920:fps=30"));
        assert!(filter.contains("colorchannelmixer=rr=0.393"));
        assert!(filter.contains("box=1:boxcolor=black@0.45"));
        assert!(filter.contains("fontcolor=0xFF00AA"));
        assert!(filter.contains("x=(w-text_w)/2:y=h-text_h-96"));
        assert!(!filter.contains("alpha="));
        assert!(!filter.contains("fade=t="));
        assert!(!args.iter().any(|arg| arg.contains("CHAPTER ONE")));
        assert!(filter.contains("textfile=/tmp/card-text.txt"));
    }

    #[test]
    fn title_card_contain_pads_with_background_color() {
        let spec = TitleCardSpec {
            background_color: "#AABBCC".to_owned(),
            fit: TitleCardFit::Contain,
            text: String::new(),
            ..TitleCardSpec::default()
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(args.iter().any(|arg| arg.contains(
            "scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2:color=0xAABBCC"
        )));
        assert!(!args.iter().any(|arg| arg.contains("drawtext=")));
    }

    #[test]
    fn title_card_no_text_does_not_require_font_or_drawtext() {
        let spec = TitleCardSpec {
            text: String::new(),
            font_file: PathBuf::new(),
            layout: TitleCardLayout::Center,
            ..TitleCardSpec::default()
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(!args.iter().any(|arg| arg.contains("drawtext")));
        assert!(!args.iter().any(|arg| arg.contains("fontfile")));
        let frame_args = title_card_args(
            &spec,
            TitleCardMode::Frame {
                at_seconds: 2.5,
                output: PathBuf::from("/tmp/frame.png"),
            },
        );
        assert!(frame_args.iter().any(|arg| arg == "-frames:v"));
        assert!(frame_args.iter().any(|arg| arg == "png"));
        assert!(frame_args.iter().any(|arg| arg == "2.500"));
        assert!(!frame_args.iter().any(|arg| arg.contains("anullsrc")));
        assert!(!frame_args.iter().any(|arg| arg.contains("aac")));
        assert_eq!(
            frame_args.last().map(String::as_str),
            Some("/tmp/frame.png")
        );
    }

    #[test]
    fn title_card_clamps_numbers_and_rejects_invalid_colors() {
        let spec = TitleCardSpec {
            duration_seconds: 999.0,
            fade_in_seconds: 12.0,
            fade_out_seconds: -2.0,
            width: 1921,
            height: 1081,
            fps: 99,
            background_color: "#010203".to_owned(),
            ..TitleCardSpec::default()
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(
            args.iter()
                .any(|arg| arg.contains("s=1922x1082:r=24:d=60.000"))
        );
        assert!(
            args.iter()
                .any(|arg| arg.contains("fade=t=in:st=0:d=3.000"))
        );
        assert!(!args.iter().any(|arg| arg.contains("fade=t=out")));

        let short = TitleCardSpec {
            duration_seconds: 0.5,
            text: "hi".to_owned(),
            text_file: Some(PathBuf::from("/tmp/t.txt")),
            font_file: PathBuf::from("/tmp/f.ttf"),
            ..TitleCardSpec::default()
        };
        let short_args = title_card_args(
            &short,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(filter_arg(&short_args).contains("alpha='min(t/0.5,1)'"));

        for color in ["red", "#FFF", "#GGGGGG", "FFFFFF", "#FFFFFFFF"] {
            let mut bad = TitleCardSpec::default();
            bad.background_color = color.to_owned();
            assert!(matches!(
                build_title_card_ffmpeg_args(
                    &bad,
                    &TitleCardMode::Video {
                        output: PathBuf::from("/tmp/out.mp4"),
                    },
                ),
                Err(MediaProbeError::InvalidSpec(_))
            ));
            let mut bad_text = TitleCardSpec {
                text: "hi".to_owned(),
                text_file: Some(PathBuf::from("/tmp/t.txt")),
                font_file: PathBuf::from("/tmp/f.ttf"),
                ..TitleCardSpec::default()
            };
            bad_text.text_color = color.to_owned();
            assert!(matches!(
                build_title_card_ffmpeg_args(
                    &bad_text,
                    &TitleCardMode::Video {
                        output: PathBuf::from("/tmp/out.mp4"),
                    },
                ),
                Err(MediaProbeError::InvalidSpec(_))
            ));
        }
    }

    #[test]
    fn title_card_filters_cover_each_layout_font_size_motion_and_look() {
        let base = TitleCardSpec {
            text: "TEXT".to_owned(),
            text_file: Some(PathBuf::from("/tmp/title-text.txt")),
            font_file: PathBuf::from("/tmp/font.ttc"),
            ..TitleCardSpec::default()
        };
        let layouts = [
            (TitleCardLayout::Center, "x=(w-text_w)/2:y=(h-text_h)/2"),
            (TitleCardLayout::LowerThird, "x=(w-text_w)/2:y=h-text_h-54"),
            (TitleCardLayout::TopLeft, "x=54:y=54"),
            (TitleCardLayout::BottomLeft, "x=54:y=h-text_h-54"),
        ];
        for (layout, expected) in layouts {
            let spec = TitleCardSpec {
                layout,
                ..base.clone()
            };
            let args = title_card_args(
                &spec,
                TitleCardMode::Video {
                    output: PathBuf::from("/tmp/out.mp4"),
                },
            );
            assert!(filter_arg(&args).contains(expected));
        }
        let none_spec = TitleCardSpec {
            layout: TitleCardLayout::None,
            ..base.clone()
        };
        let none_args = title_card_args(
            &none_spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        assert!(!none_args.iter().any(|arg| arg.contains("drawtext")));

        for (size, expected) in [
            (TitleCardFontSize::Small, "fontsize=49"),
            (TitleCardFontSize::Medium, "fontsize=70"),
            (TitleCardFontSize::Large, "fontsize=92"),
            (TitleCardFontSize::XLarge, "fontsize=130"),
        ] {
            let spec = TitleCardSpec {
                font_size: size,
                ..base.clone()
            };
            let args = title_card_args(
                &spec,
                TitleCardMode::Video {
                    output: PathBuf::from("/tmp/out.mp4"),
                },
            );
            assert!(filter_arg(&args).contains(expected));
        }
        let plain_spec = TitleCardSpec {
            text_style: TitleCardTextStyle::Plain,
            ..base.clone()
        };
        let plain_args = title_card_args(
            &plain_spec,
            TitleCardMode::Video {
                output: PathBuf::from("/tmp/out.mp4"),
            },
        );
        let plain_filter = filter_arg(&plain_args);
        assert!(!plain_filter.contains("shadowcolor"));
        assert!(!plain_filter.contains("box=1"));

        let motion_cases = [
            (TitleCardMotion::Static, None),
            (TitleCardMotion::PushIn, Some("zoompan=z='1+0.12*in/120'")),
            (
                TitleCardMotion::PullOut,
                Some("zoompan=z='1.12-0.12*in/120'"),
            ),
            (
                TitleCardMotion::PanLeft,
                Some("zoompan=z='1.12':x='(iw-iw/zoom)*(1-in/120)'"),
            ),
            (
                TitleCardMotion::PanRight,
                Some("zoompan=z='1.12':x='(iw-iw/zoom)*in/120'"),
            ),
        ];
        let motion_base = TitleCardSpec {
            text: String::new(),
            ..TitleCardSpec::default()
        };
        for (motion, expected) in motion_cases {
            let spec = TitleCardSpec {
                motion,
                ..motion_base.clone()
            };
            let args = title_card_args(
                &spec,
                TitleCardMode::Video {
                    output: PathBuf::from("/tmp/out.mp4"),
                },
            );
            let filter = filter_arg(&args);
            match expected {
                Some(expected) => assert!(filter.contains(expected), "{motion:?}: {filter}"),
                None => assert!(!filter.contains("zoompan")),
            }
        }

        let look_cases = [
            (TitleCardLook::None, None),
            (
                TitleCardLook::Dim,
                Some("eq=brightness=-0.18:contrast=0.82"),
            ),
            (TitleCardLook::Mono, Some("hue=s=0")),
            (TitleCardLook::Sepia, Some("colorchannelmixer=rr=0.393")),
            (TitleCardLook::Blur, Some("gblur=sigma=12")),
        ];
        for (look, expected) in look_cases {
            let spec = TitleCardSpec {
                look,
                ..motion_base.clone()
            };
            let args = title_card_args(
                &spec,
                TitleCardMode::Video {
                    output: PathBuf::from("/tmp/out.mp4"),
                },
            );
            let filter = filter_arg(&args);
            match expected {
                Some(expected) => assert!(filter.contains(expected), "{look:?}: {filter}"),
                None => assert!(
                    !filter.contains("eq=brightness")
                        && !filter.contains("hue=s=0")
                        && !filter.contains("colorchannelmixer")
                        && !filter.contains("gblur")
                ),
            }
        }
    }

    #[test]
    fn title_card_escapes_colon_quote_and_backslash_in_filter_paths() {
        assert_eq!(escape_filter_value("/tmp/a:b"), "/tmp/a\\\\:b");
        assert_eq!(escape_filter_value("/tmp/a'b"), "/tmp/a\\\\\\'b");
        assert_eq!(escape_filter_value("/tmp/a\\b"), "/tmp/a\\\\\\\\b");
        let text_file = PathBuf::from("/tmp/t:e'x\\t.txt");
        let font_file = PathBuf::from("/tmp/f:o'n\\t.ttf");
        let spec = TitleCardSpec {
            text: "TEXT".to_owned(),
            text_file: Some(text_file.clone()),
            font_file: font_file.clone(),
            ..TitleCardSpec::default()
        };
        let args = title_card_args(
            &spec,
            TitleCardMode::Frame {
                at_seconds: 0.0,
                output: PathBuf::from("/tmp/out.png"),
            },
        );
        let filter = filter_arg(&args);
        let escaped_text = escape_filter_value(&text_file.to_string_lossy());
        let escaped_font = escape_filter_value(&font_file.to_string_lossy());
        assert!(escaped_text.contains("\\\\:"));
        assert!(escaped_text.contains("\\\\\\'"));
        assert!(escaped_text.contains("\\\\\\\\"));
        assert!(filter.contains(&format!("fontfile={escaped_font}")));
        assert!(filter.contains(&format!("textfile={escaped_text}")));
        assert!(!args.iter().any(|arg| arg.contains("TEXT")));
    }

    #[test]
    fn drawtext_support_parsing_checks_filter_token() {
        assert!(parse_drawtext_filter_support(
            " T.. = Timeline support\n ... drawtext            V->V       Draw text on top of video frames.\n"
        ));
        assert!(parse_drawtext_filter_support(
            " ... drawtext            V->V       Draw text on top of video frames.\r\n"
        ));
        assert!(!parse_drawtext_filter_support(
            " ... drawbox             V->V       Draw a colored box on the input image.\n"
        ));
        assert!(!parse_drawtext_filter_support(
            " ... drawtextx           V->V       Not drawtext.\n"
        ));
        assert!(!parse_drawtext_filter_support(
            " ... subtitles           V->V       Does not use the drawtext filter.\n"
        ));
    }
}
