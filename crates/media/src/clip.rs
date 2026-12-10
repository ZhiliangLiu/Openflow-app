use std::fs::File;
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
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use types::CancellationToken;

use crate::contracts::ClipContent;
use crate::contracts::ClipMaterializationError;
use crate::contracts::ClipMaterializationRequest;
use crate::contracts::ClipMaterializer;
use crate::contracts::MaterializedClip;

const WAIT_POLL: Duration = Duration::from_millis(10);
const MAX_RUN_TIME: Duration = Duration::from_secs(300);
const MAX_CLIP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PROBE_BYTES: usize = 256 * 1024;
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
        let ffmpeg =
            find_program("ffmpeg").ok_or(ClipMaterializationError::CapabilityUnavailable)?;
        let ffprobe =
            find_program("ffprobe").ok_or(ClipMaterializationError::CapabilityUnavailable)?;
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
        first_frame: u64,
        frame_count: u64,
        has_audio: bool,
        stem: &str,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        let end_frame = first_frame
            .checked_add(frame_count)
            .ok_or(ClipMaterializationError::InvalidRequest)?;
        if has_audio && !self.has_audio_stream(request.path(), cancel)? {
            return Err(ClipMaterializationError::MissingAudioTrack);
        }
        let start = filter_time(request.media_clip_start());
        let end = filter_time(request.media_clip_end());
        let video = format!(
            "[0:v:0]trim=start_frame={first_frame}:end_frame={end_frame},setpts=PTS-STARTPTS[video]"
        );
        let filter = if has_audio {
            format!("{video};[0:a:0]atrim=start={start}:end={end},asetpts=PTS-STARTPTS[audio]")
        } else {
            video
        };
        let output = self.staging_root.join(format!("{stem}.mp4"));
        let log = self.staging_root.join(format!("{stem}.log"));
        let mut command = Command::new(&self.ffmpeg);
        command
            .arg("-hide_banner")
            .arg("-nostdin")
            .arg("-nostats")
            .arg("-loglevel")
            .arg("error")
            .arg("-n")
            .arg("-i")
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
            .arg("-use_editlist")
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
            .run_ffmpeg(command, &log, cancel)
            .and_then(|()| self.verify_video(&output, frame_count, last_frame_offset, cancel))
            .and_then(|()| read_clip(&output, "video/mp4", request, frame_count));
        remove_file(&output);
        remove_file(&log);
        result
    }

    fn materialize_audio(
        &self,
        request: &ClipMaterializationRequest,
        stem: &str,
        cancel: &CancellationToken,
    ) -> Result<MaterializedClip, ClipMaterializationError> {
        if !self.has_audio_stream(request.path(), cancel)? {
            return Err(ClipMaterializationError::MissingAudioTrack);
        }
        let start = filter_time(request.media_clip_start());
        let end = filter_time(request.media_clip_end());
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
            .run_ffmpeg(command, &log, cancel)
            .and_then(|()| self.verify_audio(&output, request.clip_duration(), cancel))
            .and_then(|()| read_clip(&output, "audio/wav", request, 0));
        remove_file(&output);
        remove_file(&log);
        result
    }

    fn run_ffmpeg(
        &self,
        mut command: Command,
        log: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), ClipMaterializationError> {
        let log_file = File::create(log).map_err(|_| ClipMaterializationError::EncodeFailed)?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file));
        let mut child = command.spawn().map_err(|error| spawn_error(&error))?;
        let status = wait_for_exit(&mut child, cancel)?;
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
        let probed = self.run_ffprobe(&arguments, output, cancel)?;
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
        if first.abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        let expected_last = last_frame_offset.as_secs_f64();
        if (last - expected_last).abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        if times.windows(2).any(|pair| pair[1] <= pair[0]) {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        Ok(())
    }

    fn verify_audio(
        &self,
        output: &Path,
        expected: Duration,
        cancel: &CancellationToken,
    ) -> Result<(), ClipMaterializationError> {
        let arguments = [
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nokey=1:noprint_wrappers=1",
        ];
        let probed = self.run_ffprobe(&arguments, output, cancel)?;
        let probed_duration =
            first_seconds(&probed).ok_or(ClipMaterializationError::DecodeFailed)?;
        let expected = expected.as_secs_f64();
        if (probed_duration - expected).abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(ClipMaterializationError::ExactBoundaryUnavailable);
        }
        Ok(())
    }

    fn has_audio_stream(
        &self,
        path: &Path,
        cancel: &CancellationToken,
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
        let probed = self.run_ffprobe(&arguments, path, cancel)?;
        Ok(probed.iter().any(|byte| byte.is_ascii_digit()))
    }

    fn run_ffprobe(
        &self,
        arguments: &[&str],
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ClipMaterializationError> {
        let mut command = Command::new(&self.ffprobe);
        command
            .args(arguments)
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
        let status = wait_for_exit(&mut child, cancel);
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
        if !status.success() {
            return Err(ClipMaterializationError::DecodeFailed);
        }
        if bytes.len() > MAX_PROBE_BYTES {
            return Err(ClipMaterializationError::TooLarge);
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
        let stem = clip_stem();
        match request.content() {
            ClipContent::Video {
                first_frame,
                frame_count,
                has_audio,
            } => {
                if frame_count == 0 {
                    return Err(ClipMaterializationError::InvalidRequest);
                }
                self.materialize_video(request, first_frame, frame_count, has_audio, &stem, cancel)
            }
            ClipContent::Audio => self.materialize_audio(request, &stem, cancel),
        }
    }
}

fn read_clip(
    path: &Path,
    mime_type: &str,
    request: &ClipMaterializationRequest,
    frame_count: u64,
) -> Result<MaterializedClip, ClipMaterializationError> {
    let metadata = std::fs::metadata(path).map_err(|_| ClipMaterializationError::EncodeFailed)?;
    if metadata.len() == 0 || metadata.len() > MAX_CLIP_BYTES {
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

fn wait_for_exit(
    child: &mut Child,
    cancel: &CancellationToken,
) -> Result<ExitStatus, ClipMaterializationError> {
    let started = Instant::now();
    loop {
        if cancel.is_cancelled() {
            terminate(child);
            return Err(ClipMaterializationError::Cancelled);
        }
        if started.elapsed() > MAX_RUN_TIME {
            terminate(child);
            return Err(ClipMaterializationError::TimedOut);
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
    std::str::from_utf8(bytes)
        .ok()?
        .lines()
        .find_map(|line| line.trim().parse::<f64>().ok())
}

fn frame_times(bytes: &[u8]) -> Vec<f64> {
    std::str::from_utf8(bytes)
        .map(|text| {
            text.lines()
                .filter_map(|line| line.trim().trim_end_matches(',').parse::<f64>().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn filter_time(time: Duration) -> String {
    format!("{}.{:09}", time.as_secs(), time.subsec_nanos())
}

fn clip_stem() -> String {
    let sequence = CLIP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("clip-{}-{nanos}-{sequence}", std::process::id())
}

fn find_program(name: &str) -> Option<PathBuf> {
    let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(&executable))
        .find(|candidate| is_executable(candidate))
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
