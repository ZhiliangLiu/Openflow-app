use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use types::CancellationToken;

const RENDER_POLL_INTERVAL: Duration = Duration::from_millis(50);
const RENDER_MAX_RUNTIME: Duration = Duration::from_secs(60 * 60);
const PROBE_MAX_RUNTIME: Duration = Duration::from_secs(30);
const MAX_STDERR_BYTES: u64 = 64 * 1024;
const MAX_PROBE_STDOUT_BYTES: u64 = 256 * 1024;
const MAX_ANALYSIS_STDERR_BYTES: u64 = 1024 * 1024;
const MAX_FRAME_STDOUT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaQualityProbe {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub fps: Option<f64>,
    pub black_frame_ratio: Option<f32>,
    pub peak_audio_dbfs: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaProbeError {
    ToolUnavailable(String),
    IoFailure(String),
    CommandFailed { tool: String, stderr: String },
    Cancelled,
    TimedOut,
}

impl std::fmt::Display for MediaProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolUnavailable(tool) => write!(f, "required media tool unavailable: {tool}"),
            Self::IoFailure(msg) => write!(f, "media probe I/O error: {msg}"),
            Self::CommandFailed { tool, stderr } => {
                write!(f, "{tool} failed: {}", stderr.trim())
            }
            Self::Cancelled => write!(f, "media probe command cancelled"),
            Self::TimedOut => write!(f, "media probe command timed out"),
        }
    }
}

impl std::error::Error for MediaProbeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConcatAudio {
    Silence,
    Source,
    Track(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcatSegment {
    pub visual_path: Option<PathBuf>,
    pub is_still_image: bool,
    pub duration_ms: u64,
    pub in_point_ms: u64,
    pub audio: ConcatAudio,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualSimilarityScores {
    pub upper_region_color_similarity: f32,
    pub lower_region_color_similarity: f32,
    pub lighting_delta: f32,
}

pub trait VisualSimilarityScorer: Send + Sync {
    fn compare(
        &self,
        reference_path: &Path,
        candidate_path: &Path,
    ) -> Result<VisualSimilarityScores, MediaProbeError>;
}

#[derive(Clone, Debug)]
pub struct FfmpegQualityProber {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl FfmpegQualityProber {
    pub fn new(ffmpeg: PathBuf, ffprobe: PathBuf) -> Self {
        Self { ffmpeg, ffprobe }
    }

    pub fn from_system_path() -> Result<Self, MediaProbeError> {
        let ffmpeg = find_executable("ffmpeg")
            .ok_or_else(|| MediaProbeError::ToolUnavailable("ffmpeg".into()))?;
        let ffprobe = find_executable("ffprobe")
            .ok_or_else(|| MediaProbeError::ToolUnavailable("ffprobe".into()))?;
        Ok(Self::new(ffmpeg, ffprobe))
    }

    pub fn probe_media_quality(&self, path: &Path) -> Result<MediaQualityProbe, MediaProbeError> {
        let started = Instant::now();
        let mut probe_cmd = Command::new(&self.ffprobe);
        probe_cmd
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,r_frame_rate:format=duration",
                "-of",
                "flat=s=_",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path);
        let probe_out = run_bounded_command(
            &mut probe_cmd,
            PROBE_MAX_RUNTIME,
            MAX_PROBE_STDOUT_BYTES,
            MAX_STDERR_BYTES,
        )
        .inspect_err(|_| {
            logging::warn!(
                operation = "probe",
                error.code = "media.probe_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.probe_failed"
            );
        })?;

        if !probe_out.status.success() {
            logging::warn!(
                operation = "probe",
                error.code = "media.probe_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.probe_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: String::from_utf8_lossy(&probe_out.stderr).into_owned(),
            });
        }

        let stdout = String::from_utf8_lossy(&probe_out.stdout);
        let mut metrics = parse_ffprobe_flat(&stdout);

        let mut black_cmd = Command::new(&self.ffmpeg);
        black_cmd
            .args(["-v", "info", "-protocol_whitelist", "file", "-i"])
            .arg(path)
            .args([
                "-vf",
                "blackdetect=d=0.1:pix_th=0.10",
                "-an",
                "-f",
                "null",
                "-",
            ]);
        if let Ok(black_out) = run_bounded_command(
            &mut black_cmd,
            PROBE_MAX_RUNTIME,
            MAX_STDERR_BYTES,
            MAX_ANALYSIS_STDERR_BYTES,
        ) && black_out.status.success()
        {
            let stderr = String::from_utf8_lossy(&black_out.stderr);
            let total_black_s = parse_blackdetect_seconds(&stderr);
            if let Some(dur_ms) = metrics.duration_ms
                && dur_ms > 0
            {
                let ratio = (total_black_s / ((dur_ms as f64) / 1000.0)).clamp(0.0, 1.0) as f32;
                metrics.black_frame_ratio = Some(ratio);
            }
        }

        let mut vol_cmd = Command::new(&self.ffmpeg);
        vol_cmd
            .args(["-v", "info", "-protocol_whitelist", "file", "-i"])
            .arg(path)
            .args(["-vn", "-af", "volumedetect", "-f", "null", "-"]);
        if let Ok(vol_out) = run_bounded_command(
            &mut vol_cmd,
            PROBE_MAX_RUNTIME,
            MAX_STDERR_BYTES,
            MAX_ANALYSIS_STDERR_BYTES,
        ) && vol_out.status.success()
        {
            let stderr = String::from_utf8_lossy(&vol_out.stderr);
            metrics.peak_audio_dbfs = parse_volumedetect_max_db(&stderr);
        }

        logging::info!(
            operation = "probe",
            duration_ms = started.elapsed().as_millis() as u64,
            "media.probe_completed"
        );
        Ok(metrics)
    }

    pub fn has_audio_stream(&self, path: &Path) -> Result<bool, MediaProbeError> {
        let mut cmd = Command::new(&self.ffprobe);
        cmd.args([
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
        let out = run_bounded_command(
            &mut cmd,
            PROBE_MAX_RUNTIME,
            MAX_STDERR_BYTES,
            MAX_STDERR_BYTES,
        )?;
        if !out.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffprobe".into(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        Ok(!String::from_utf8_lossy(&out.stdout).trim().is_empty())
    }

    pub fn render_rough_cut(
        &self,
        segments: &[ConcatSegment],
        width: u32,
        height: u32,
        fps: u32,
        output_path: &Path,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, MediaProbeError> {
        if segments.is_empty() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "rough cut has no renderable segments".into(),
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
        let args = build_rough_cut_ffmpeg_args(&resolved, width, height, fps, output_path);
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
                    operation = "render_rough_cut",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_rough_cut_failed"
                );
                MediaProbeError::IoFailure(error.to_string())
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
                        "rough cut stderr reader terminated unexpectedly"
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
                        operation = "render_rough_cut",
                        error.code = "media.encode_failed",
                        duration_ms = started.elapsed().as_millis() as u64,
                        "media.render_rough_cut_failed"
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
                operation = "render_rough_cut",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_rough_cut_failed"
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
                    operation = "render_rough_cut",
                    error.code = "media.encode_failed",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "media.render_rough_cut_failed"
                );
                return Err(MediaProbeError::IoFailure(error.to_string()));
            }
        };
        if metadata.len() == 0 {
            if !existed_before {
                remove_partial_output(output_path);
            }
            logging::warn!(
                operation = "render_rough_cut",
                error.code = "media.encode_failed",
                duration_ms = started.elapsed().as_millis() as u64,
                "media.render_rough_cut_failed"
            );
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "rough cut render produced an empty file".into(),
            });
        }
        logging::info!(
            operation = "render_rough_cut",
            count = segments.len() as u64,
            bytes = metadata.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "media.render_rough_cut_completed"
        );
        Ok(output_path.to_path_buf())
    }

    fn resolve_segment_audio(&self, segment: &ConcatSegment) -> ConcatSegment {
        match &segment.audio {
            ConcatAudio::Source => {}
            ConcatAudio::Silence | ConcatAudio::Track(_) => return segment.clone(),
        }
        let Some(path) = segment.visual_path.as_deref() else {
            return segment_with_audio(segment, ConcatAudio::Silence);
        };
        match self.has_audio_stream(path) {
            Ok(true) => segment.clone(),
            Ok(false) => segment_with_audio(segment, ConcatAudio::Silence),
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    reason = %error,
                    "rough cut source audio probe failed"
                );
                segment_with_audio(segment, ConcatAudio::Silence)
            }
        }
    }

    pub fn extract_rgb_frame_48x48(&self, path: &Path) -> Result<Vec<u8>, MediaProbeError> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-v", "error", "-protocol_whitelist", "file", "-i"])
            .arg(path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=48:48:flags=area",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ]);
        let out = run_bounded_command(
            &mut cmd,
            PROBE_MAX_RUNTIME,
            MAX_FRAME_STDOUT_BYTES,
            MAX_STDERR_BYTES,
        )?;
        if !out.status.success() {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        if out.stdout.len() < 48 * 48 * 3 {
            return Err(MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "decoded frame buffer shorter than 48x48 rgb24".into(),
            });
        }
        Ok(out.stdout[..48 * 48 * 3].to_vec())
    }

    pub fn compare_visual_similarity(
        &self,
        reference_path: &Path,
        candidate_path: &Path,
    ) -> Result<VisualSimilarityScores, MediaProbeError> {
        let ref_frame = self.extract_rgb_frame_48x48(reference_path)?;
        let cand_frame = self.extract_rgb_frame_48x48(candidate_path)?;
        score_rgb_frames_48x48(&ref_frame, &cand_frame).ok_or_else(|| {
            MediaProbeError::CommandFailed {
                tool: "ffmpeg".into(),
                stderr: "invalid rgb24 frame dimensions for similarity scoring".into(),
            }
        })
    }
}

impl VisualSimilarityScorer for FfmpegQualityProber {
    fn compare(
        &self,
        reference_path: &Path,
        candidate_path: &Path,
    ) -> Result<VisualSimilarityScores, MediaProbeError> {
        self.compare_visual_similarity(reference_path, candidate_path)
    }
}

pub fn score_rgb_frames_48x48(
    reference_rgb: &[u8],
    candidate_rgb: &[u8],
) -> Option<VisualSimilarityScores> {
    const DIM: usize = 48;
    const EXPECTED: usize = DIM * DIM * 3;
    if reference_rgb.len() != EXPECTED || candidate_rgb.len() != EXPECTED {
        return None;
    }

    let upper_region_color_similarity =
        region_histogram_cosine(reference_rgb, candidate_rgb, DIM, 12..36, 4..24);
    let lower_region_color_similarity =
        region_histogram_cosine(reference_rgb, candidate_rgb, DIM, 10..38, 24..44);
    let ref_luma = mean_luma(reference_rgb);
    let cand_luma = mean_luma(candidate_rgb);
    let lighting_delta = (ref_luma - cand_luma).abs().clamp(0.0, 1.0);

    Some(VisualSimilarityScores {
        upper_region_color_similarity,
        lower_region_color_similarity,
        lighting_delta,
    })
}

fn region_histogram_cosine(
    a: &[u8],
    b: &[u8],
    width: usize,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
) -> f32 {
    let mut hist_a = [0.0f64; 64];
    let mut hist_b = [0.0f64; 64];
    for y in ys {
        for x in xs.clone() {
            let idx = (y * width + x) * 3;
            let bin_a = (((a[idx] as usize) >> 6) << 4)
                | (((a[idx + 1] as usize) >> 6) << 2)
                | ((a[idx + 2] as usize) >> 6);
            let bin_b = (((b[idx] as usize) >> 6) << 4)
                | (((b[idx + 1] as usize) >> 6) << 2)
                | ((b[idx + 2] as usize) >> 6);
            hist_a[bin_a] += 1.0;
            hist_b[bin_b] += 1.0;
        }
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for i in 0..64 {
        dot += hist_a[i] * hist_b[i];
        norm_a += hist_a[i] * hist_a[i];
        norm_b += hist_b[i] * hist_b[i];
    }
    if norm_a <= f64::EPSILON || norm_b <= f64::EPSILON {
        return 0.0;
    }
    (dot / (norm_a.sqrt() * norm_b.sqrt())).clamp(0.0, 1.0) as f32
}

fn mean_luma(rgb: &[u8]) -> f32 {
    let mut sum = 0.0f64;
    let count = (rgb.len() / 3).max(1) as f64;
    for chunk in rgb.as_chunks::<3>().0 {
        let r = f64::from(chunk[0]) / 255.0;
        let g = f64::from(chunk[1]) / 255.0;
        let b = f64::from(chunk[2]) / 255.0;
        sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
    }
    (sum / count) as f32
}

pub fn encode_silence_wav(duration_ms: u64, sample_rate: u32) -> Vec<u8> {
    let rate = sample_rate.clamp(8_000, 96_000);
    let clamped_ms = duration_ms.clamp(100, 600_000);
    let num_samples = ((u64::from(rate) * clamped_ms) / 1000).max(1) as u32;
    let data_bytes = num_samples.saturating_mul(2);
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = rate.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    out.resize(44 + data_bytes as usize, 0u8);
    out
}

pub fn parse_ffprobe_flat(output: &str) -> MediaQualityProbe {
    let mut probe = MediaQualityProbe::default();
    for line in output.lines() {
        let Some((key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let val = raw_val.trim().trim_matches('"');
        match key.trim() {
            "streams_stream_0_width" => probe.width = val.parse::<u32>().ok(),
            "streams_stream_0_height" => probe.height = val.parse::<u32>().ok(),
            "format_duration" => {
                if let Ok(secs) = val.parse::<f64>()
                    && secs.is_finite()
                    && secs >= 0.0
                {
                    probe.duration_ms = Some((secs * 1000.0).round() as u64);
                }
            }
            "streams_stream_0_r_frame_rate" => {
                probe.fps = parse_rational_fps(val);
            }
            _ => {}
        }
    }
    probe
}

pub fn parse_blackdetect_seconds(stderr: &str) -> f64 {
    let mut total = 0.0f64;
    for line in stderr.lines() {
        if let Some(idx) = line.find("black_duration:") {
            let tail = &line[idx + "black_duration:".len()..];
            let token = tail.split_whitespace().next().unwrap_or("");
            if let Ok(secs) = token.parse::<f64>()
                && secs.is_finite()
                && secs > 0.0
            {
                total += secs;
            }
        }
    }
    total
}

pub fn parse_volumedetect_max_db(stderr: &str) -> Option<f32> {
    for line in stderr.lines() {
        if let Some(idx) = line.find("max_volume:") {
            let tail = line[idx + "max_volume:".len()..].trim();
            let token = tail.split_whitespace().next()?;
            if let Ok(db) = token.parse::<f32>()
                && db.is_finite()
            {
                return Some(db);
            }
        }
    }
    None
}

pub fn build_rough_cut_ffmpeg_args(
    segments: &[ConcatSegment],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        OsString::from("-hide_banner"),
        OsString::from("-nostdin"),
        OsString::from("-nostats"),
        OsString::from("-loglevel"),
        OsString::from("error"),
        OsString::from("-n"),
    ];
    let safe_w = (width.max(2).saturating_add(1)) & !1;
    let safe_h = (height.max(2).saturating_add(1)) & !1;
    let safe_fps = fps.max(1);
    let mut video_inputs = Vec::with_capacity(segments.len());
    let mut audio_inputs: Vec<Option<usize>> = Vec::with_capacity(segments.len());
    let mut next_input = 0usize;

    for segment in segments {
        let video_input = next_input;
        video_inputs.push(video_input);
        next_input += 1;
        let duration_s = ((segment.duration_ms.max(100)) as f64) / 1000.0;
        match segment.visual_path.as_deref() {
            Some(path) if segment.is_still_image => {
                args.extend([
                    OsString::from("-protocol_whitelist"),
                    OsString::from("file"),
                    OsString::from("-loop"),
                    OsString::from("1"),
                    OsString::from("-t"),
                    OsString::from(format!("{duration_s:.3}")),
                    OsString::from("-i"),
                    path.as_os_str().to_os_string(),
                ]);
            }
            Some(path) => {
                let in_point_s = (segment.in_point_ms as f64) / 1000.0;
                args.extend([
                    OsString::from("-protocol_whitelist"),
                    OsString::from("file"),
                ]);
                if segment.in_point_ms > 0 {
                    args.extend([
                        OsString::from("-ss"),
                        OsString::from(format!("{in_point_s:.3}")),
                    ]);
                }
                args.extend([
                    OsString::from("-t"),
                    OsString::from(format!("{duration_s:.3}")),
                    OsString::from("-i"),
                    path.as_os_str().to_os_string(),
                ]);
            }
            None => {
                args.extend([
                    OsString::from("-f"),
                    OsString::from("lavfi"),
                    OsString::from("-t"),
                    OsString::from(format!("{duration_s:.3}")),
                    OsString::from("-i"),
                    OsString::from(format!("color=c=0x1a1a1a:s={safe_w}x{safe_h}:r={safe_fps}")),
                ]);
            }
        }
        match &segment.audio {
            ConcatAudio::Source => audio_inputs.push(Some(video_input)),
            ConcatAudio::Track(path) => {
                let audio_input = next_input;
                audio_inputs.push(Some(audio_input));
                next_input += 1;
                args.extend([
                    OsString::from("-protocol_whitelist"),
                    OsString::from("file"),
                    OsString::from("-t"),
                    OsString::from(format!("{duration_s:.3}")),
                    OsString::from("-i"),
                    path.as_os_str().to_os_string(),
                ]);
            }
            ConcatAudio::Silence => audio_inputs.push(None),
        }
    }

    if !segments.is_empty() {
        let mut filter_parts = Vec::with_capacity(segments.len() * 2 + 1);
        let mut concat_inputs = String::new();
        for (index, input) in video_inputs.iter().enumerate() {
            let segment = &segments[index];
            let duration_s = ((segment.duration_ms.max(100)) as f64) / 1000.0;
            if segment.is_still_image || segment.visual_path.is_none() {
                filter_parts.push(format!(
                    "[{input}:v]scale={safe_w}:{safe_h}:force_original_aspect_ratio=decrease,pad={safe_w}:{safe_h}:(ow-iw)/2:(oh-ih)/2,fps={safe_fps},setsar=1[v{index}]"
                ));
            } else {
                filter_parts.push(format!(
                    "[{input}:v]scale={safe_w}:{safe_h}:force_original_aspect_ratio=decrease,pad={safe_w}:{safe_h}:(ow-iw)/2:(oh-ih)/2,fps={safe_fps},tpad=stop_mode=clone:stop_duration={duration_s:.3},trim=duration={duration_s:.3},setpts=PTS-STARTPTS,setsar=1[v{index}]"
                ));
            }
            concat_inputs.push_str(&format!("[v{index}]"));
        }
        filter_parts.push(format!(
            "{concat_inputs}concat=n={}:v=1:a=0[vout]",
            segments.len()
        ));

        let mut audio_concat_inputs = String::new();
        for (index, input) in audio_inputs.iter().enumerate() {
            let duration_s = ((segments[index].duration_ms.max(100)) as f64) / 1000.0;
            match input {
                Some(input) => filter_parts.push(format!(
                    "[{input}:a]atrim=duration={duration_s:.3},asetpts=PTS-STARTPTS,aformat=sample_rates=48000:channel_layouts=stereo,apad=whole_dur={duration_s:.3}[a{index}]"
                )),
                None => filter_parts.push(format!(
                    "aevalsrc=0|0:d={duration_s:.3}:s=48000:c=stereo[a{index}]"
                )),
            }
            audio_concat_inputs.push_str(&format!("[a{index}]"));
        }
        filter_parts.push(format!(
            "{audio_concat_inputs}concat=n={}:v=0:a=1[aout]",
            segments.len()
        ));

        args.extend([
            OsString::from("-filter_complex"),
            OsString::from(filter_parts.join(";")),
        ]);
        args.extend([OsString::from("-map"), OsString::from("[vout]")]);
        args.extend([OsString::from("-map"), OsString::from("[aout]")]);
        args.extend([
            OsString::from("-c:v"),
            OsString::from("libx264"),
            OsString::from("-pix_fmt"),
            OsString::from("yuv420p"),
            OsString::from("-c:a"),
            OsString::from("aac"),
            OsString::from("-b:a"),
            OsString::from("192k"),
        ]);
    }
    args.push(output_path.as_os_str().to_os_string());

    args
}

fn segment_with_audio(segment: &ConcatSegment, audio: ConcatAudio) -> ConcatSegment {
    ConcatSegment {
        visual_path: segment.visual_path.clone(),
        is_still_image: segment.is_still_image,
        duration_ms: segment.duration_ms,
        in_point_ms: segment.in_point_ms,
        audio,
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
                "rough cut partial output cleanup failed"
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
                "rough cut render termination failed"
            );
        }
    }
    if let Err(error) = child.wait() {
        logging::debug!(
            state = "degraded",
            reason = %error,
            "rough cut render wait failed"
        );
    }
}

fn parse_rational_fps(raw: &str) -> Option<f64> {
    if let Some((num, den)) = raw.split_once('/') {
        let n = num.trim().parse::<f64>().ok()?;
        let d = den.trim().parse::<f64>().ok()?;
        if n > 0.0 && d > 0.0 && n.is_finite() && d.is_finite() {
            let fps = n / d;
            if fps.is_finite() && fps > 0.0 {
                return Some(fps);
            }
        }
        return None;
    }
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    // GUI apps launched from Finder/Dock get a minimal PATH without Homebrew/MacPorts directories.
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

    #[test]
    fn parses_ffprobe_blackdetect_and_volumedetect() {
        let flat = "\
streams_stream_0_width=1920
streams_stream_0_height=1080
streams_stream_0_r_frame_rate=\"24000/1001\"
format_duration=\"4.500000\"
";
        let probe = parse_ffprobe_flat(flat);
        assert_eq!(probe.width, Some(1920));
        assert_eq!(probe.height, Some(1080));
        assert_eq!(probe.duration_ms, Some(4500));
        assert!(probe.fps.is_some_and(|f| (f - 23.976).abs() < 0.01));

        let black = "[blackdetect @ 0x1] black_start:0 black_end:0.35 black_duration:0.35\n\
                     [blackdetect @ 0x1] black_start:4.2 black_end:4.5 black_duration:0.30\n";
        assert!((parse_blackdetect_seconds(black) - 0.65).abs() < 1e-6);

        let vol = "[Parsed_volumedetect_0 @ 0x1] mean_volume: -14.2 dB\n\
                   [Parsed_volumedetect_0 @ 0x1] max_volume: -0.3 dB\n";
        assert_eq!(parse_volumedetect_max_db(vol), Some(-0.3));
    }

    fn video_segment(path: &str, duration_ms: u64, audio: ConcatAudio) -> ConcatSegment {
        ConcatSegment {
            visual_path: Some(PathBuf::from(path)),
            is_still_image: false,
            duration_ms,
            in_point_ms: 0,
            audio,
        }
    }

    #[test]
    fn builds_rough_cut_concat_command_with_trim_and_placeholder() {
        let args = build_rough_cut_ffmpeg_args(
            &[
                ConcatSegment {
                    visual_path: Some(PathBuf::from("shot_01.mp4")),
                    is_still_image: false,
                    duration_ms: 3000,
                    in_point_ms: 1500,
                    audio: ConcatAudio::Track(PathBuf::from("line_01.wav")),
                },
                ConcatSegment {
                    visual_path: Some(PathBuf::from("shot_02.png")),
                    is_still_image: true,
                    duration_ms: 2000,
                    in_point_ms: 0,
                    audio: ConcatAudio::Silence,
                },
                ConcatSegment {
                    visual_path: None,
                    is_still_image: false,
                    duration_ms: 1000,
                    in_point_ms: 0,
                    audio: ConcatAudio::Silence,
                },
            ],
            1920,
            1080,
            24,
            Path::new("rough_cut.mp4"),
        );
        assert!(args.iter().any(|a| a == "-loop"));
        assert!(args.iter().any(|a| a == "-ss"));
        assert!(args.iter().any(|a| a == "1.500"));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.starts_with("color=c=0x1a1a1a:s=1920x1080"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("concat=n=3:v=1:a=0[vout]"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("[1:a]atrim=duration=3.000"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("aformat=sample_rates=48000:channel_layouts=stereo"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("apad=whole_dur=3.000"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("aevalsrc=0|0:d=2.000:s=48000:c=stereo[a1]"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("concat=n=3:v=0:a=1[aout]"))
        }));
        assert!(args.iter().any(|a| a == "[aout]"));
        assert!(args.iter().any(|a| a == "aac"));
    }

    #[test]
    fn source_audio_uses_the_video_input_instead_of_silence() {
        let args = build_rough_cut_ffmpeg_args(
            &[
                video_segment("shot_01.mp4", 2000, ConcatAudio::Source),
                video_segment("shot_02.mp4", 1000, ConcatAudio::Silence),
            ],
            1280,
            720,
            24,
            Path::new("out.mp4"),
        );
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("[0:a]atrim=duration=2.000"))
        }));
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("aevalsrc=0|0:d=1.000:s=48000:c=stereo[a1]"))
        }));
        assert_eq!(
            args.iter().filter(|arg| arg.to_str() == Some("-i")).count(),
            2
        );
    }

    #[test]
    fn rounds_odd_dimensions_to_even_for_yuv420p() {
        let args = build_rough_cut_ffmpeg_args(
            &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
            1081,
            721,
            24,
            Path::new("out.mp4"),
        );
        assert!(
            args.iter()
                .any(|a| a.to_str().is_some_and(|s| s.contains("scale=1082:722")))
        );
        assert!(args.iter().any(|a| {
            a.to_str()
                .is_some_and(|s| s.contains("tpad=stop_mode=clone"))
        }));
    }

    #[test]
    fn cancelled_render_stops_before_spawning_ffmpeg() {
        let prober = FfmpegQualityProber::new(
            PathBuf::from("missing-ffmpeg"),
            PathBuf::from("missing-ffprobe"),
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = prober
            .render_rough_cut(
                &[video_segment("shot_01.mp4", 1000, ConcatAudio::Silence)],
                1280,
                720,
                24,
                Path::new("out.mp4"),
                &cancel,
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
        let args = build_rough_cut_ffmpeg_args(
            &[ConcatSegment {
                visual_path: Some(raw_visual.clone()),
                is_still_image: false,
                duration_ms: 1000,
                in_point_ms: 0,
                audio: ConcatAudio::Silence,
            }],
            1280,
            720,
            24,
            &raw_output,
        );
        assert!(args.iter().any(|a| a == raw_visual.as_os_str()));
        assert_eq!(
            args.last().map(OsString::as_os_str),
            Some(raw_output.as_os_str())
        );
    }

    #[test]
    fn scores_rgb_frames_for_continuity_and_lighting_drift() {
        let identical = vec![120u8; 48 * 48 * 3];
        let same = score_rgb_frames_48x48(&identical, &identical).expect("scores");
        assert!((same.upper_region_color_similarity - 1.0).abs() < 1e-4);
        assert!((same.lower_region_color_similarity - 1.0).abs() < 1e-4);
        assert!(same.lighting_delta < 1e-4);

        let bright = vec![240u8; 48 * 48 * 3];
        let shifted = score_rgb_frames_48x48(&identical, &bright).expect("scores");
        assert!(shifted.lighting_delta > 0.4);
        assert!(shifted.upper_region_color_similarity < 0.1);
    }

    #[test]
    fn encodes_valid_silence_wav_header_and_length() {
        let wav = encode_silence_wav(500, 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 8_000 * 2);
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
        std::fs::set_permissions(
            &fallback_executable,
            std::fs::Permissions::from_mode(0o755),
        )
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
}
