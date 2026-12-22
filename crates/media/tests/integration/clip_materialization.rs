use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;
use std::time::Instant;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use media::clip::FfmpegClipMaterializer;
use media::contracts::AudioFacts;
use media::contracts::ClipContent;
use media::contracts::ClipMaterializationError;
use media::contracts::ClipMaterializationRequest;
use media::contracts::ClipMaterializer;
use media::contracts::FrameSchedule;
use media::contracts::MediaFacts;
use media::contracts::MediaTimeRange;
use media::contracts::MediaType;
use media::contracts::ScheduledFrame;
use media::playback::PixelSize;
use types::CancellationToken;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn vfr_facts() -> MediaFacts {
    let frames = [(0, 100), (100, 200), (300, 100), (400, 500), (900, 100)]
        .into_iter()
        .map(|(presentation_time, duration)| {
            ScheduledFrame::new(
                Duration::from_millis(presentation_time),
                Duration::from_millis(duration),
            )
        })
        .collect();
    MediaFacts::new()
        .with_media_type(MediaType::Video)
        .with_dimensions(PixelSize(64, 64))
        .with_duration(Duration::from_secs(1))
        .with_frame_schedule(FrameSchedule::new(frames).expect("frame schedule"))
}

fn materializer(staging: &Path) -> Option<FfmpegClipMaterializer> {
    match FfmpegClipMaterializer::from_system_path(staging.to_path_buf()) {
        Ok(materializer) => Some(materializer),
        Err(error) => {
            eprintln!("skipping clip materialization test: ffmpeg unavailable: {error:?}");
            None
        }
    }
}

fn frame_times(ffprobe: &Path, path: &Path) -> Vec<f64> {
    let output = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-ignore_editlist",
            "1",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe output");
    assert!(output.status.success(), "ffprobe failed");
    String::from_utf8(output.stdout)
        .expect("ffprobe text")
        .lines()
        .filter_map(|line| line.trim().trim_end_matches(',').parse::<f64>().ok())
        .collect()
}

fn decoded(ffmpeg: &Path, path: &Path, arguments: &[&str]) -> Vec<u8> {
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(arguments)
        .arg("-")
        .output()
        .expect("ffmpeg decode");
    assert!(output.status.success(), "ffmpeg decode failed");
    output.stdout
}

#[test]
fn video_clip_materializes_exact_display_frames() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let request = ClipMaterializationRequest::video(
        &vfr_facts(),
        fixture("vfr.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");
    assert_eq!(
        request.content(),
        ClipContent::Video {
            first_frame: 1,
            frame_count: 2,
            has_audio: false,
        }
    );

    let clip = materializer
        .materialize_clip(&request, &CancellationToken::new())
        .expect("clip");

    assert_eq!(clip.mime_type(), "video/mp4");
    assert_eq!(clip.frame_count(), 2);
    assert_eq!(clip.clip_start(), Duration::from_millis(100));
    assert_eq!(clip.clip_end(), Duration::from_millis(400));
    let output = staging.path().join("materialized.mp4");
    std::fs::write(&output, clip.bytes()).expect("write clip");
    let times = frame_times(materializer.ffprobe_path(), &output);
    assert_eq!(times.len(), 2);
    assert!(times[0].abs() < 0.001);
    assert!((times[1] - 0.2).abs() < 0.001);
}

#[test]
fn video_clip_starts_at_the_covering_display_frame() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let range =
        MediaTimeRange::new(Duration::from_millis(150), Duration::from_millis(350)).expect("range");
    let request = ClipMaterializationRequest::video(
        &vfr_facts(),
        fixture("vfr.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");
    assert_eq!(request.clip_start(), Duration::from_millis(100));
    assert_eq!(request.clip_end(), Duration::from_millis(400));
    assert_eq!(
        request.content(),
        ClipContent::Video {
            first_frame: 1,
            frame_count: 2,
            has_audio: false,
        }
    );

    let clip = materializer
        .materialize_clip(&request, &CancellationToken::new())
        .expect("clip");

    let output = staging.path().join("covering.mp4");
    std::fs::write(&output, clip.bytes()).expect("write clip");
    let times = frame_times(materializer.ffprobe_path(), &output);
    assert_eq!(times.len(), 2);
    assert!(times[0].abs() < 0.001);
    assert!((times[1] - 0.2).abs() < 0.001);
}

#[test]
fn video_clip_with_late_sound_stays_in_sync() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let duration = Duration::from_secs(2);
    let times = (0..48).map(|index| duration * index / 48).collect();
    let facts = MediaFacts::new()
        .with_media_type(MediaType::Video)
        .with_dimensions(PixelSize(64, 64))
        .with_duration(duration)
        .with_audio(AudioFacts::new())
        .with_frame_schedule(
            FrameSchedule::from_presentation_times(times, Some(duration)).expect("frame schedule"),
        );
    let range = MediaTimeRange::new(Duration::ZERO, Duration::from_millis(1500)).expect("range");
    let request = ClipMaterializationRequest::video(
        &facts,
        fixture("flash_and_beep.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");

    let clip = materializer
        .materialize_clip(&request, &CancellationToken::new())
        .expect("clip");

    let output = staging.path().join("in_sync.mp4");
    std::fs::write(&output, clip.bytes()).expect("write clip");
    let times = frame_times(materializer.ffprobe_path(), &output);
    assert_eq!(times.len(), 36);
    assert!(times[0].abs() < 0.001);
    assert!((times[35] - 35.0 / 24.0).abs() < 0.001);
    let brightness = decoded(
        materializer.ffmpeg_path(),
        &output,
        &["-vf", "scale=1:1", "-pix_fmt", "gray", "-f", "rawvideo"],
    );
    let flash = brightness
        .iter()
        .position(|luma| *luma > 128)
        .expect("flash");
    assert_eq!(flash, 24);
    let samples = decoded(
        materializer.ffmpeg_path(),
        &output,
        &[
            "-af",
            "aresample=48000:async=1:first_pts=0",
            "-ac",
            "1",
            "-f",
            "u8",
        ],
    );
    let beep = samples
        .iter()
        .position(|sample| sample.abs_diff(128) > 64)
        .expect("beep");
    assert!((beep as f64 / 48_000.0 - times[flash]).abs() < 0.005);
}

#[test]
fn audio_clip_materializes_exact_half_open_range() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let range =
        MediaTimeRange::new(Duration::from_millis(50), Duration::from_millis(150)).expect("range");
    let request = ClipMaterializationRequest::audio(fixture("tone.wav"), "fixture-revision", range);

    let clip = materializer
        .materialize_clip(&request, &CancellationToken::new())
        .expect("clip");

    assert_eq!(clip.mime_type(), "audio/wav");
    assert_eq!(clip.frame_count(), 0);
    assert_eq!(clip.clip_start(), Duration::from_millis(50));
    assert_eq!(clip.clip_end(), Duration::from_millis(150));
    let output = staging.path().join("materialized.wav");
    std::fs::write(&output, clip.bytes()).expect("write clip");
    let samples = decoded(materializer.ffmpeg_path(), &output, &["-f", "s16le"]);
    assert_eq!(samples.len(), 1600);
}

#[test]
fn missing_ffmpeg_reports_a_capability_diagnostic_without_staging_artifacts() {
    let staging = tempfile::tempdir().expect("staging");
    let materializer = FfmpegClipMaterializer::new(
        staging.path().join("missing-ffmpeg"),
        staging.path().join("missing-ffprobe"),
        staging.path().to_path_buf(),
    );
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let request = ClipMaterializationRequest::video(
        &vfr_facts(),
        fixture("vfr.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");

    assert_eq!(
        materializer
            .materialize_clip(&request, &CancellationToken::new())
            .err(),
        Some(ClipMaterializationError::CapabilityUnavailable)
    );
    assert_eq!(
        std::fs::read_dir(staging.path())
            .expect("staging listing")
            .count(),
        0
    );
}

#[test]
fn cancelled_materialization_reports_cancelled_without_staging_artifacts() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let request = ClipMaterializationRequest::video(
        &vfr_facts(),
        fixture("vfr.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");
    let cancel = CancellationToken::new();
    cancel.cancel();

    assert_eq!(
        materializer.materialize_clip(&request, &cancel).err(),
        Some(ClipMaterializationError::Cancelled)
    );
    assert_eq!(
        std::fs::read_dir(staging.path())
            .expect("staging listing")
            .count(),
        0
    );
}

#[test]
fn inexact_frame_boundaries_are_rejected_without_substitution() {
    let staging = tempfile::tempdir().expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let frames = [(0, 100), (100, 100), (200, 200)]
        .into_iter()
        .map(|(presentation_time, duration)| {
            ScheduledFrame::new(
                Duration::from_millis(presentation_time),
                Duration::from_millis(duration),
            )
        })
        .collect();
    let facts = MediaFacts::new()
        .with_media_type(MediaType::Video)
        .with_dimensions(PixelSize(64, 64))
        .with_duration(Duration::from_secs(1))
        .with_frame_schedule(FrameSchedule::new(frames).expect("frame schedule"));
    let range = MediaTimeRange::new(Duration::ZERO, Duration::from_millis(400)).expect("range");
    let request =
        ClipMaterializationRequest::video(&facts, fixture("vfr.mp4"), "fixture-revision", range)
            .expect("request");
    assert_eq!(
        request.content(),
        ClipContent::Video {
            first_frame: 0,
            frame_count: 3,
            has_audio: false,
        }
    );

    assert_eq!(
        materializer
            .materialize_clip(&request, &CancellationToken::new())
            .err(),
        Some(ClipMaterializationError::ExactBoundaryUnavailable)
    );
    assert!(
        std::fs::read_dir(staging.path())
            .expect("staging listing")
            .next()
            .is_none()
    );
}

#[test]
fn clip_paths_with_spaces_and_non_ascii_names_are_passed_literally() {
    let staging = tempfile::Builder::new()
        .prefix("clip staging \u{96e8}\u{591c} ")
        .tempdir()
        .expect("staging");
    let Some(materializer) = materializer(staging.path()) else {
        return;
    };
    let source = staging.path().join("\u{6e90} \u{7d20}\u{6750} vfr.mp4");
    std::fs::copy(fixture("vfr.mp4"), &source).expect("copy fixture");
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let request =
        ClipMaterializationRequest::video(&vfr_facts(), source, "fixture-revision", range)
            .expect("request");

    let clip = materializer
        .materialize_clip(&request, &CancellationToken::new())
        .expect("clip");

    assert_eq!(clip.frame_count(), 2);
    assert_eq!(clip.clip_start(), Duration::from_millis(100));
    assert_eq!(clip.clip_end(), Duration::from_millis(400));
}

#[cfg(unix)]
#[test]
fn cancellation_terminates_a_running_ffmpeg_process() {
    let staging = tempfile::tempdir().expect("staging");
    let script = staging.path().join("slow-ffmpeg.sh");
    std::fs::write(&script, "#!/bin/sh\nexec sleep 30\n").expect("script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("permissions");
    let materializer = FfmpegClipMaterializer::new(
        script.clone(),
        staging.path().join("ffprobe"),
        staging.path().to_path_buf(),
    );
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let request = ClipMaterializationRequest::video(
        &vfr_facts(),
        fixture("vfr.mp4"),
        "fixture-revision",
        range,
    )
    .expect("request");
    let cancel = CancellationToken::new();
    let cancelling = cancel.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        cancelling.cancel();
    });

    let started = Instant::now();
    let result = materializer.materialize_clip(&request, &cancel);
    canceller.join().expect("canceller");

    assert_eq!(result.err(), Some(ClipMaterializationError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(10));
    let remaining = std::fs::read_dir(staging.path())
        .expect("staging listing")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().as_os_str() != script.file_name().expect("script name"))
        .count();
    assert_eq!(remaining, 0);
}
