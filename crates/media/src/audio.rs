use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use std::time::Instant;

use types::CancellationToken;

use crate::clip::wait_for_exit;
use crate::contracts::ClipMaterializationError;

const MAX_AUDIO_BYTES: usize = 32 * 1024 * 1024;

static AUDIO_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioConversionError {
    ToolUnavailable,
    InvalidInput,
    TooLarge,
    TimedOut,
    Cancelled,
    EncodeFailed,
}

#[derive(Clone, Copy, Debug)]
struct AudioEncoding {
    sample_rate: Option<u32>,
    bitrate_kbps: u16,
}

#[derive(Clone, Debug)]
pub struct AudioConverter {
    ffmpeg: PathBuf,
    staging_root: PathBuf,
}

impl AudioConverter {
    pub fn new(ffmpeg: PathBuf, staging_root: PathBuf) -> Self {
        Self {
            ffmpeg,
            staging_root,
        }
    }

    pub fn ffmpeg_path(&self) -> &Path {
        &self.ffmpeg
    }

    pub fn convert_wav(
        &self,
        bytes: &[u8],
        sample_rate: Option<u32>,
        bitrate_kbps: u16,
        cancel: &CancellationToken,
        limit: Duration,
    ) -> Result<Vec<u8>, AudioConversionError> {
        if !is_wav(bytes) {
            return Err(AudioConversionError::InvalidInput);
        }
        if bytes.len() > MAX_AUDIO_BYTES {
            return Err(AudioConversionError::TooLarge);
        }
        if !self.staging_root.is_dir() {
            return Err(AudioConversionError::ToolUnavailable);
        }
        if cancel.is_cancelled() {
            return Err(AudioConversionError::Cancelled);
        }
        let stem = random_stem();
        let input = self.staging_root.join(format!("{stem}.wav"));
        let output = self.staging_root.join(format!("{stem}.mp3"));
        let encoding = AudioEncoding {
            sample_rate,
            bitrate_kbps,
        };
        let result = self.convert_written(&input, &output, bytes, encoding, cancel, limit);
        remove_file(&input);
        remove_file(&output);
        result
    }

    fn convert_written(
        &self,
        input: &Path,
        output: &Path,
        bytes: &[u8],
        encoding: AudioEncoding,
        cancel: &CancellationToken,
        limit: Duration,
    ) -> Result<Vec<u8>, AudioConversionError> {
        write_exclusive_input(input, bytes)?;
        let bitrate = format!("{}k", encoding.bitrate_kbps);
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
            .arg(input)
            .arg("-vn")
            .arg("-c:a")
            .arg("libmp3lame")
            .arg("-b:a")
            .arg(&bitrate);
        if let Some(rate) = encoding.sample_rate {
            command.arg("-ar").arg(rate.to_string());
        }
        command
            .arg("-f")
            .arg("mp3")
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                AudioConversionError::ToolUnavailable
            }
            _ => AudioConversionError::EncodeFailed,
        })?;
        let status = wait_for_exit(
            &mut child,
            cancel,
            Instant::now(),
            limit,
            Some((output, MAX_AUDIO_BYTES as u64)),
        );
        match status {
            Ok(status) if status.success() => {}
            Ok(_) => return Err(AudioConversionError::EncodeFailed),
            Err(ClipMaterializationError::Cancelled) => {
                return Err(AudioConversionError::Cancelled);
            }
            Err(ClipMaterializationError::TimedOut) => {
                return Err(AudioConversionError::TimedOut);
            }
            Err(ClipMaterializationError::TooLarge) => return Err(AudioConversionError::TooLarge),
            Err(_) => return Err(AudioConversionError::EncodeFailed),
        }
        let metadata = std::fs::metadata(output).map_err(|_| AudioConversionError::EncodeFailed)?;
        if metadata.len() == 0 {
            return Err(AudioConversionError::EncodeFailed);
        }
        if metadata.len() > MAX_AUDIO_BYTES as u64 {
            return Err(AudioConversionError::TooLarge);
        }
        std::fs::read(output).map_err(|_| AudioConversionError::EncodeFailed)
    }
}

fn random_stem() -> String {
    let sequence = AUDIO_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut first = RandomState::new().build_hasher();
    first.write_u32(std::process::id());
    first.write_u64(sequence);
    let high = first.finish();
    let mut second = RandomState::new().build_hasher();
    second.write_u64(high);
    second.write_u64(sequence);
    let low = second.finish();
    format!("audio-{high:016x}{low:016x}")
}

fn write_exclusive_input(path: &Path, bytes: &[u8]) -> Result<(), AudioConversionError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
            AudioConversionError::ToolUnavailable
        }
        _ => AudioConversionError::EncodeFailed,
    })?;
    file.write_all(bytes)
        .map_err(|_| AudioConversionError::EncodeFailed)
}

fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE"
}

fn remove_file(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            logging::debug!(
                state = "degraded",
                "error.code" = "media.audio_conversion_cleanup_failed",
                "audio conversion staging cleanup failed"
            );
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn wav() -> Vec<u8> {
        b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x44\xac\x00\x00\x88\x58\x01\x00\x02\x00\x10\x00data\x00\x00\x00\x00".to_vec()
    }

    fn script(directory: &Path, body: &str, name: &str) -> PathBuf {
        let path = directory.join(name);
        std::fs::write(&path, body).expect("script");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("permissions");
        path
    }

    #[test]
    fn converts_wav_with_libmp3lame_and_removes_staging_files() {
        let temp = tempfile::tempdir().expect("tempdir");
        let staging = temp.path().join("staging");
        std::fs::create_dir_all(&staging).expect("staging");
        let log = temp.path().join("args.txt");
        let ffmpeg = script(
            temp.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\nfor last; do :; done\nprintf 'ID3mp3' > \"$last\"\n",
                log.display()
            ),
            "ffmpeg-stub.sh",
        );
        let converter = AudioConverter::new(ffmpeg, staging.clone());
        let bytes = converter
            .convert_wav(
                &wav(),
                Some(44_100),
                128,
                &CancellationToken::new(),
                Duration::from_secs(10),
            )
            .expect("conversion");
        assert_eq!(bytes, b"ID3mp3");
        let arguments = std::fs::read_to_string(&log).expect("arguments");
        for expected in [
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "file",
            "-vn",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
            "-ar",
            "44100",
            "-f",
            "mp3",
        ] {
            assert!(arguments.lines().any(|line| line == expected), "{expected}");
        }
        let remaining = std::fs::read_dir(&staging).expect("staging list").count();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn missing_tools_invalid_input_and_timeouts_fail_clearly() {
        let temp = tempfile::tempdir().expect("tempdir");
        let staging = temp.path().join("staging");
        std::fs::create_dir_all(&staging).expect("staging");
        let cancel = CancellationToken::new();
        let missing = AudioConverter::new(temp.path().join("missing-ffmpeg"), staging.clone());
        assert_eq!(
            missing.convert_wav(&wav(), None, 128, &cancel, Duration::from_secs(5)),
            Err(AudioConversionError::ToolUnavailable)
        );

        let ffmpeg = script(
            temp.path(),
            "#!/bin/sh\nfor last; do :; done\nprintf 'ID3mp3' > \"$last\"\n",
            "ffmpeg-stub.sh",
        );
        let converter = AudioConverter::new(ffmpeg.clone(), staging.clone());
        assert_eq!(
            converter.convert_wav(b"not a wave", None, 128, &cancel, Duration::from_secs(5)),
            Err(AudioConversionError::InvalidInput)
        );

        let slow = script(
            temp.path(),
            "#!/bin/sh\nsleep 2\nfor last; do :; done\nprintf 'ID3mp3' > \"$last\"\n",
            "ffmpeg-slow.sh",
        );
        let slow = AudioConverter::new(slow, staging);
        assert_eq!(
            slow.convert_wav(&wav(), None, 128, &cancel, Duration::from_millis(50)),
            Err(AudioConversionError::TimedOut)
        );
    }

    #[test]
    fn exclusive_input_rejects_symlinks_and_sets_private_mode() {
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path().join("target.txt");
        std::fs::write(&target, b"original").expect("target");
        let link = temp.path().join("staged.wav");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert_eq!(
            write_exclusive_input(&link, b"overwrite"),
            Err(AudioConversionError::EncodeFailed)
        );
        assert_eq!(std::fs::read(&target).expect("read target"), b"original");

        let fresh = temp.path().join("fresh.wav");
        write_exclusive_input(&fresh, b"payload").expect("fresh write");
        let mode = std::fs::metadata(&fresh)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert_ne!(random_stem(), random_stem());
    }
}
