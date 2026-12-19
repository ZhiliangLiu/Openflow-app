use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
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
    Cancelled,
    TimedOut,
}

impl std::fmt::Display for MediaProbeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolUnavailable(tool) => write!(formatter, "required media tool unavailable: {tool}"),
            Self::IoFailure(message) => write!(formatter, "media probe I/O error: {message}"),
            Self::CommandFailed { tool, stderr } => {
                write!(formatter, "{tool} failed: {}", stderr.trim())
            }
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
        let seconds = raw.trim().parse::<f64>().ok().filter(|value| {
            value.is_finite() && *value > 0.0
        });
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
            .map(|segment| segment.duration_ms.max(100))
            .fold(0u64, u64::saturating_add);
        let args = build_assembled_film_ffmpeg_args(
            &resolved,
            width,
            height,
            fps,
            output_path,
            profile,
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
        let duration_s = ((segment.duration_ms.max(100)) as f64) / 1000.0;
        args.extend([
            OsString::from("-protocol_whitelist"),
            OsString::from("file"),
            OsString::from("-t"),
            OsString::from(format!("{duration_s:.3}")),
            OsString::from("-i"),
            segment.visual_path.as_os_str().to_os_string(),
        ]);
        match segment.audio {
            ConcatAudio::Source => audio_inputs.push(Some(index)),
            ConcatAudio::Silence => audio_inputs.push(None),
        }
    }

    if !segments.is_empty() {
        let mut filter_parts = Vec::with_capacity(segments.len() * 2 + 2);
        let mut concat_inputs = String::new();
        for (index, segment) in segments.iter().enumerate() {
            let duration_s = ((segment.duration_ms.max(100)) as f64) / 1000.0;
            filter_parts.push(format!(
                "[{index}:v]scale={safe_width}:{safe_height}:force_original_aspect_ratio=decrease,pad={safe_width}:{safe_height}:(ow-iw)/2:(oh-ih)/2,fps={safe_fps},tpad=stop_mode=clone:stop_duration={duration_s:.3},trim=duration={duration_s:.3},setpts=PTS-STARTPTS,setsar=1[v{index}]"
            ));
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
                    "[{input}:a]atrim=duration={duration_s:.3},asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,apad=whole_dur={duration_s:.3}[a{index}]"
                )),
                None => filter_parts.push(format!(
                    "aevalsrc=0|0:d={duration_s:.3}:s=48000:c=stereo,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[a{index}]"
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

fn read_render_progress(
    pipe: impl Read,
    total_ms: u64,
    progress: Arc<dyn Fn(f32) + Send + Sync>,
) {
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

fn segment_with_audio(segment: &ConcatSegment, audio: ConcatAudio) -> ConcatSegment {
    ConcatSegment {
        visual_path: segment.visual_path.clone(),
        duration_ms: segment.duration_ms,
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
        }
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
            arg.to_str()
                .is_some_and(|value| value.contains("[0:a]atrim=duration=3.000"))
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo"))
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
    fn export_args_stay_unchanged() {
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
            "-t",
            "1.000",
            "-i",
            "shot_01.mp4",
            "-filter_complex",
            "[0:v]scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,fps=24,tpad=stop_mode=clone:stop_duration=1.000,trim=duration=1.000,setpts=PTS-STARTPTS,setsar=1[v0];[v0]concat=n=1:v=1:a=0[vout];aevalsrc=0|0:d=1.000:s=48000:c=stereo,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo[a0];[a0]concat=n=1:v=0:a=1[aout]",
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
            arg.to_str()
                .is_some_and(|value| value.contains("[0:a]atrim=duration=2.000"))
        }));
        assert!(args.iter().any(|arg| {
            arg.to_str()
                .is_some_and(|value| value.contains("[1:a]atrim=duration=1.000"))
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
        assert!(
            args.iter()
                .any(|arg| arg.to_str().is_some_and(|value| value.contains("scale=1082:722")))
        );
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
        std::fs::set_permissions(
            &path_executable,
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("permissions");
        let path = std::env::join_paths([path_dir.as_path()]).expect("path");
        assert_eq!(
            find_in("ffmpeg", Some(path), &fallbacks),
            Some(path_executable)
        );
    }
}
