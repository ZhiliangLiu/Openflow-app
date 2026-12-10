use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use media::clip::FfmpegClipMaterializer;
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

fn pcm_bytes(ffmpeg: &Path, path: &Path) -> usize {
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "s16le", "-"])
        .output()
        .expect("ffmpeg decode");
    assert!(output.status.success(), "ffmpeg decode failed");
    output.stdout.len()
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
    assert_eq!(pcm_bytes(materializer.ffmpeg_path(), &output), 1600);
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
