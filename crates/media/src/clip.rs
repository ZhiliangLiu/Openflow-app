use std::collections::hash_map::RandomState;
use std::fs::OpenOptions;
use std::hash::BuildHasher;
use std::hash::Hasher;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use types::CancellationToken;

use crate::contracts::ClipContent;
use crate::contracts::ClipMaterializationError;
use crate::contracts::ClipMaterializationRequest;
use crate::contracts::ClipMaterializer;
use crate::contracts::MaterializedClip;

const WAIT_POLL: Duration = Duration::from_millis(10);
const MAX_RUN_TIME: Duration = Duration::from_secs(300);
const MAX_CLIP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PROBE_BYTES: usize = 8 * 1024 * 1024;
const TIMESTAMP_TOLERANCE_SECONDS: f64 = 0.001;

static CLIP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct FfmpegClipMaterializer {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    staging_root: PathBuf,
}

impl FfmpegClipMaterializer {
    pub fn new(ffmpeg: PathBuf, ffprobe: PathBuf, staging_root: PathBuf) -> Self {
        Self {
            ffmpeg,
            ffprobe,
            staging_root,
        }
    }

    pub fn from_system_path(staging_root: PathBuf) -> Result<Self, ClipMaterializationError> {
        let ffmpeg = crate::probe::find_executable("ffmpeg")
            .ok_or(ClipMaterializationError::CapabilityUnavailable)?;
        let ffprobe = crate::probe::find_executable("ffprobe")
            .ok_or(ClipMaterializationError::CapabilityUnavailable)?;
        Ok(Self::new(ffmpeg, ffprobe, staging_root))
    }

    pub fn ffmpeg_path(&self) -> &Path {
        &self.ffmpeg
    }

    pub fn ffprobe_path(&self) -> &Path {
        &self.ffprobe
    }

    pub fn staging_root(&self) -> &Path {
        &self.staging_root
    }

    fn materialize_video(
        &self,
        request: &ClipMaterializationRequest,
        stem: &str,
        started: Instant,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        let (first_frame, frame_count, has_audio) = match request.content() {
            ClipContent::Video {
                first_frame,
                frame_count,
                has_audio,
            } => (first_frame, frame_count, has_audio),
            ClipContent::Audio => return Err(ClipMaterializationError::InvalidRequest),
        };
        if frame_count == 0 {
            return Err(ClipMaterializationError::InvalidRequest);
        }
        let end_frame = first_frame
            .checked_add(frame_count)
            .ok_or(ClipMaterializationError::InvalidRequest)?;
        if has_audio && !self.has_audio_stream(request.path(), cancel, started)? {
            return Err(ClipMaterializationError::MissingAudioTrack);
        }
        let video = format!(
            "[0:v:0]trim=start_frame={first_frame}:end_frame={end_frame},setpts=PTS-STARTPTS[video]"
        );
        let filter = if has_audio {
            let video_start = self.video_start(request.path(), cancel, started)?;
            let start = video_start + request.clip_start().as_secs_f64();
            let end = video_start + request.clip_end().as_secs_f64();
            format!("{video};[0:a:0]atrim=start={start}:end={end},asetpts=PTS-({start})/TB[audio]")
        } else {
            video
        };
        let output = self.staging_root.join(format!("{stem}.mp4"));
        let log = self.staging_root.join(format!("{stem}.log"));
        let command_arguments = [
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "error",
            "-n",
            "-copyts",
            "-protocol_whitelist",
            "file",
            "-i",
        ];
        let mut command = Command::new(&self.ffmpeg);
        command
            .args(command_arguments)
            .arg(request.path())
            .arg("-filter_complex")
            .arg(filter)
            .arg("-map")
            .arg("[video]");
        if has_audio {
            command
                .arg("-map")
                .arg("[audio]")
                .arg("-c:a")
                .arg("aac")
                .arg("-b:a")
                .arg("192k");
        }
        command
            .arg("-c:v")
            .arg("libx264")
            .arg("-preset")
            .arg("fast")
            .arg("-crf")
            .arg("18")
            .arg("-pix_fmt")
            .arg("yuv420p")
            .arg("-movflags")
            .arg("+faststart")
            .arg("-bf")
            .arg("0")
            .arg("-fps_mode")
            .arg("passthrough")
            .arg("-f")
            .arg("mp4")
            .arg(&output);
        let last_frame_offset = request
            .last_frame_presentation()
            .saturating_sub(request.clip_start());
        let result = self
            .run_ffmpeg(command, &log, &output, cancel, started)
            .and_then(|()| verify_output_size(&output))
            .and_then(|()| {
                self.verify_video(&output, frame_count, last_frame_offset, cancel, started)
            })
            .and_then(|()| read_clip(&output, "video/mp4", request, frame_count));
        remove_file(&output);
        remove_file(&log);
        result
    }

    fn materialize_audio(
        &self,
        request: &ClipMaterializationRequest,
        stem: &str,
        started: Instant,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        if !self.has_audio_stream(request.path(), cancel, started)? {
            return Err(ClipMaterializationError::MissingAudioTrack);
        }
        let start = filter_time(request.clip_start());
        let end = filter_time(request.clip_end());
        let filter = format!("[0:a:0]atrim=start={start}:end={end},asetpts=PTS-STARTPTS[audio]");
        let output = self.staging_root.join(format!("{stem}.wav"));
        let log = self.staging_root.join(format!("{stem}.log"));
        let mut command = Command::new(&self.ffmpeg);
        command
            .arg("-hide_banner")
            .arg("-nostdin")
            .arg("-nostats")
            .arg("-loglevel")
            .arg("error")
            .arg("-n")
            .arg("-protocol_whitelist")
            .arg("file")
            .arg("-i")
            .arg(request.path())
            .arg("-filter_complex")
            .arg(filter)
            .arg("-map")
            .arg("[audio]")
            .arg("-vn")
            .arg("-c:a")
            .arg("pcm_s16le")
            .arg("-f")
            .arg("wav")
            .arg(&output);
        let result = self
            .run_ffmpeg(command, &log, &output, cancel, started)
            .and_then(|()| verify_output_size(&output))
            .and_then(|()| self.verify_audio(&output, request.clip_duration(), cancel, started))
            .and_then(|()| read_clip(&output, "audio/wav", request, 0));
        remove_file(&output);
        remove_file(&log);
        result
    }

    fn run_ffmpeg(
        &self,
        mut command: Command,
        log: &Path,
        output: &Path,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<(), ClipMaterializationError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let log_file = options.open(log).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                ClipMaterializationError::CapabilityUnavailable
            }
            _ => ClipMaterializationError::EncodeFailed,
        })?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file));
        let mut child = command.spawn().map_err(|error| spawn_error(&error))?;
        let status = wait_for_exit(
            &mut child,
            cancel,
            started,
            MAX_RUN_TIME,
            Some((output, MAX_CLIP_BYTES)),
        )?;
        if status.success() {
            Ok(())
        } else {
            logging::debug!(
                state = "failed",
                exit_code = status.code(),
                "clip materialization command failed"
            );
            Err(ClipMaterializationError::EncodeFailed)
        }
    }

    fn verify_video(
        &self,
        output: &Path,
        frame_count: u64,
        last_frame_offset: Duration,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<(), ClipMaterializationError> {
        let arguments = [
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
        ];
        let probed = self.run_ffprobe(&arguments, output, cancel, started)?;
        let times = frame_times(&probed);
        let probed_count =
            u64::try_from(times.len()).map_err(|_| ClipMaterializationError::DecodeFailed)?;
        if probed_count != frame_count {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        let first = times
            .first()
            .copied()
            .ok_or(ClipMaterializationError::DecodeFailed)?;
        let last = times
            .last()
            .copied()
            .ok_or(ClipMaterializationError::DecodeFailed)?;
        if !first.is_finite() || first.abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        let expected_last = last_frame_offset.as_secs_f64();
        if !last.is_finite() || (last - expected_last).abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        if times
            .windows(2)
            .any(|pair| !pair[0].is_finite() || !pair[1].is_finite() || pair[1] <= pair[0])
        {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        Ok(())
    }

    fn verify_audio(
        &self,
        output: &Path,
        expected: Duration,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<(), ClipMaterializationError> {
        let arguments = [
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nokey=1:noprint_wrappers=1",
        ];
        let probed = self.run_ffprobe(&arguments, output, cancel, started)?;
        let probed_duration =
            first_seconds(&probed).ok_or(ClipMaterializationError::DecodeFailed)?;
        if !probed_duration.is_finite() || probed_duration < 0.0 {
            return Err(ClipMaterializationError::DecodeFailed);
        }
        let expected = expected.as_secs_f64();
        if (probed_duration - expected).abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        Ok(())
    }

    fn video_start(
        &self,
        path: &Path,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<f64, ClipMaterializationError> {
        let arguments = [
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=start_time",
            "-of",
            "default=nokey=1:noprint_wrappers=1",
        ];
        let probed = self.run_ffprobe(&arguments, path, cancel, started)?;
        first_seconds(&probed).ok_or(ClipMaterializationError::DecodeFailed)
    }

    fn has_audio_stream(
        &self,
        path: &Path,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<bool, ClipMaterializationError> {
        let arguments = [
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ];
        let probed = self.run_ffprobe(&arguments, path, cancel, started)?;
        Ok(probed.iter().any(|byte| byte.is_ascii_digit()))
    }

    fn run_ffprobe(
        &self,
        arguments: &[&str],
        path: &Path,
        cancel: &CancellationToken,
        started: Instant,
    ) -> Result<Vec<u8>, ClipMaterializationError> {
        let mut command = Command::new(&self.ffprobe);
        command
            .args(arguments)
            .arg("-protocol_whitelist")
            .arg("file")
            .arg("-i")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().map_err(|error| spawn_error(&error))?;
        let Some(stdout) = child.stdout.take() else {
            terminate(&mut child);
            return Err(ClipMaterializationError::DecodeFailed);
        };
        let reader = match thread::Builder::new()
            .name("media-clip-probe".to_owned())
            .spawn(move || -> Result<Vec<u8>, std::io::Error> {
                let mut bytes = Vec::new();
                stdout
                    .take((MAX_PROBE_BYTES as u64) + 1)
                    .read_to_end(&mut bytes)?;
                Ok(bytes)
            }) {
            Ok(reader) => reader,
            Err(_) => {
                terminate(&mut child);
                return Err(ClipMaterializationError::EncodeFailed);
            }
        };
        let status = wait_for_exit(&mut child, cancel, started, MAX_RUN_TIME, None);
        let read = reader.join();
        let status = match status {
            Ok(status) => status,
            Err(error) => {
                if read.is_err() {
                    logging::debug!(
                        state = "degraded",
                        "error.code" = "media.clip_decode_failed",
                        "clip probe reader failed"
                    );
                }
                return Err(error);
            }
        };
        let bytes = match read {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) | Err(_) => return Err(ClipMaterializationError::DecodeFailed),
        };
        if bytes.len() > MAX_PROBE_BYTES {
            return Err(ClipMaterializationError::TooLarge);
        }
        if !status.success() {
            return Err(ClipMaterializationError::DecodeFailed);
        }
        Ok(bytes)
    }
}

impl ClipMaterializer for FfmpegClipMaterializer {
    fn materialize_clip(
        &self,
        request: &ClipMaterializationRequest,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        if cancel.is_cancelled() {
            return Err(ClipMaterializationError::Cancelled);
        }
        if request.clip_end() <= request.clip_start() {
            return Err(ClipMaterializationError::InvalidRequest);
        }
        if !self.staging_root.is_dir() {
            return Err(ClipMaterializationError::CapabilityUnavailable);
        }
        if !request.path().is_file() {
            return Err(ClipMaterializationError::InputUnavailable);
        }
        let started = Instant::now();
        let stem = clip_stem();
        match request.content() {
            ClipContent::Video { .. } => self.materialize_video(request, &stem, started, cancel),
            ClipContent::Audio => self.materialize_audio(request, &stem, started, cancel),
        }
    }
}

fn verify_output_size(path: &Path) -> Result<(), ClipMaterializationError> {
    let metadata = std::fs::metadata(path).map_err(|_| ClipMaterializationError::EncodeFailed)?;
    if metadata.len() == 0 {
        return Err(ClipMaterializationError::EncodeFailed);
    }
    if metadata.len() > MAX_CLIP_BYTES {
        return Err(ClipMaterializationError::TooLarge);
    }
    Ok(())
}

fn read_clip(
    path: &Path,
    mime_type: &str,
    request: &ClipMaterializationRequest,
    frame_count: u64,
) -> Result<MaterializedClip, ClipMaterializationError> {
    let metadata = std::fs::metadata(path).map_err(|_| ClipMaterializationError::EncodeFailed)?;
    if metadata.len() == 0 {
        return Err(ClipMaterializationError::EncodeFailed);
    }
    if metadata.len() > MAX_CLIP_BYTES {
        return Err(ClipMaterializationError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| ClipMaterializationError::EncodeFailed)?;
    MaterializedClip::new(
        bytes,
        mime_type,
        request.clip_start(),
        request.clip_end(),
        frame_count,
    )
}

pub(crate) fn wait_for_exit(
    child: &mut Child,
    cancel: &CancellationToken,
    started: Instant,
    limit: Duration,
    output_limit: Option<(&Path, u64)>,
) -> Result<ExitStatus, ClipMaterializationError> {
    loop {
        if cancel.is_cancelled() {
            terminate(child);
            return Err(ClipMaterializationError::Cancelled);
        }
        if started.elapsed() > limit {
            terminate(child);
            return Err(ClipMaterializationError::TimedOut);
        }
        if let Some((output, limit)) = output_limit
            && let Ok(metadata) = std::fs::metadata(output)
            && metadata.len() > limit
        {
            terminate(child);
            return Err(ClipMaterializationError::TooLarge);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(WAIT_POLL),
            Err(_) => {
                terminate(child);
                return Err(ClipMaterializationError::EncodeFailed);
            }
        }
    }
}

fn terminate(child: &mut Child) {
    match child.kill() {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {}
        Err(_) => {
            logging::debug!(
                state = "degraded",
                "error.code" = "media.clip_encode_failed",
                "clip process termination failed"
            );
        }
    }
    if child.wait().is_err() {
        logging::debug!(
            state = "degraded",
            "error.code" = "media.clip_encode_failed",
            "clip process wait failed"
        );
    }
}

fn remove_file(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            logging::debug!(
                state = "degraded",
                "error.code" = "media.clip_encode_failed",
                "clip staging cleanup failed"
            );
        }
    }
}

fn spawn_error(error: &std::io::Error) -> ClipMaterializationError {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
            ClipMaterializationError::CapabilityUnavailable
        }
        _ => ClipMaterializationError::EncodeFailed,
    }
}

fn first_seconds(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(bytes).ok()?.lines().find_map(|line| {
        line.trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    })
}

fn frame_times(bytes: &[u8]) -> Vec<f64> {
    std::str::from_utf8(bytes)
        .map(|text| {
            text.lines()
                .filter_map(|line| {
                    line.trim()
                        .trim_end_matches(',')
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn filter_time(time: Duration) -> String {
    format!("{}.{:09}", time.as_secs(), time.subsec_nanos())
}

fn clip_stem() -> String {
    let sequence = CLIP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut first = RandomState::new().build_hasher();
    first.write_u32(std::process::id());
    first.write_u64(sequence);
    let high = first.finish();
    let mut second = RandomState::new().build_hasher();
    second.write_u64(high);
    second.write_u64(sequence);
    let low = second.finish();
    format!("clip-{high:016x}{low:016x}")
}
