use std::path::{Path, PathBuf};
use std::time::Duration;

use media::contracts::{
    AudioFacts, ClipContent, ClipMaterializationError, ClipMaterializationRequest,
    ClipMaterializer, ExtractedFrame, FactRequirements, FakeClipMaterializer,
    FakeMediaFactsBackend, FrameExtractionRequest, FrameLocation, FrameSchedule,
    FrameScheduleError, FrameSelectionError, FrameSelector, MAX_FRAME_EDGE, MaterializedClip,
    MediaFactRequest, MediaFacts, MediaFactsBackend, MediaTimeRange, MediaType, ScheduledFrame,
};
use media::playback::{BgraFrame, PixelSize, PlaybackError};
use types::CancellationToken;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn schedule(entries: &[(u64, u64)]) -> FrameSchedule {
    let frames = entries
        .iter()
        .map(|(presentation_time, duration)| {
            ScheduledFrame::new(
                Duration::from_millis(*presentation_time),
                Duration::from_millis(*duration),
            )
        })
        .collect();
    FrameSchedule::new(frames).expect("valid frame schedule")
}

fn video_facts(frame_schedule: FrameSchedule, duration: Duration) -> MediaFacts {
    MediaFacts::new()
        .with_media_type(MediaType::Video)
        .with_dimensions(PixelSize(64, 64))
        .with_duration(duration)
        .with_frame_schedule(frame_schedule)
}

fn luma(frame: &BgraFrame) -> f64 {
    let mut total = 0u64;
    let mut samples = 0u64;
    for pixel in frame.bytes().as_chunks::<4>().0 {
        total += u64::from(
            (29 * u32::from(pixel[0]) + 150 * u32::from(pixel[1]) + 77 * u32::from(pixel[2])) >> 8,
        );
        samples += 1;
    }
    if samples == 0 {
        0.0
    } else {
        total as f64 / samples as f64
    }
}

#[test]
fn vfr_schedule_selects_the_displayed_frame_covering_a_moment() {
    let facts = video_facts(
        schedule(&[
            (0, 100),
            (100, 50),
            (150, 250),
            (400, 50),
            (450, 450),
            (900, 100),
        ]),
        Duration::from_millis(1000),
    );

    let first = facts.select_frame(FrameSelector::First).expect("first");
    assert_eq!(first.index(), 0);
    assert_eq!(first.presentation_time(), Duration::ZERO);
    assert_eq!(first.duration(), Duration::from_millis(100));

    let last = facts.select_frame(FrameSelector::Last).expect("last");
    assert_eq!(last.index(), 5);
    assert_eq!(last.presentation_time(), Duration::from_millis(900));
    assert_eq!(last.media_time(), Duration::from_millis(900));

    let covering = facts
        .select_frame(FrameSelector::At(Duration::from_millis(120)))
        .expect("covering");
    assert_eq!(covering.index(), 1);

    let on_frame = facts
        .select_frame(FrameSelector::At(Duration::from_millis(150)))
        .expect("frame start");
    assert_eq!(on_frame.index(), 2);

    let held = facts
        .select_frame(FrameSelector::At(Duration::from_millis(700)))
        .expect("held frame");
    assert_eq!(held.index(), 4);

    let indexed = facts.select_frame(FrameSelector::Index(3)).expect("index");
    assert_eq!(indexed.index(), 3);

    let ratio = facts
        .select_frame(FrameSelector::Ratio { basis_points: 1250 })
        .expect("ratio");
    assert_eq!(ratio.index(), 1);

    let whole = facts
        .select_frame(FrameSelector::Ratio {
            basis_points: 10_000,
        })
        .expect("whole");
    assert_eq!(whole.index(), 5);

    assert!(matches!(
        facts.select_frame(FrameSelector::At(Duration::from_millis(1000))),
        Err(FrameSelectionError::OutOfBounds { .. })
    ));
    assert!(matches!(
        facts.select_frame(FrameSelector::Index(6)),
        Err(FrameSelectionError::OutOfBounds { .. })
    ));
    assert!(matches!(
        facts.select_frame(FrameSelector::Ratio {
            basis_points: 10_001
        }),
        Err(FrameSelectionError::InvalidRatio { .. })
    ));
}

#[test]
fn frame_schedule_normalizes_origins_and_detects_vfr() {
    let normalized = FrameSchedule::new(vec![
        ScheduledFrame::new(Duration::from_millis(500), Duration::from_millis(10)),
        ScheduledFrame::new(Duration::from_millis(600), Duration::from_millis(10)),
    ])
    .expect("normalized");
    assert_eq!(normalized.frames()[0].presentation_time(), Duration::ZERO);
    assert_eq!(
        normalized.frames()[1].presentation_time(),
        Duration::from_millis(100)
    );
    assert_eq!(normalized.end_time(), Duration::from_millis(110));
    assert_eq!(normalized.origin(), Duration::from_millis(500));
    let first = normalized
        .select(FrameSelector::First, Some(Duration::from_millis(110)))
        .expect("first");
    assert_eq!(first.presentation_time(), Duration::ZERO);
    assert_eq!(first.media_time(), Duration::from_millis(500));
    assert_eq!(first.timeline_origin(), Duration::from_millis(500));

    let constant = schedule(&[(0, 40), (40, 40), (80, 40)]);
    assert!(!constant.is_variable_frame_rate());

    let variable = schedule(&[(0, 40), (40, 80), (120, 40)]);
    assert!(variable.is_variable_frame_rate());

    let from_times = FrameSchedule::from_presentation_times(
        vec![
            Duration::from_millis(900),
            Duration::ZERO,
            Duration::from_millis(400),
            Duration::from_millis(400),
        ],
        Some(Duration::from_millis(1000)),
    )
    .expect("timestamps");
    let times: Vec<Duration> = from_times
        .frames()
        .iter()
        .map(|frame| frame.presentation_time())
        .collect();
    assert_eq!(
        times,
        vec![
            Duration::ZERO,
            Duration::from_millis(400),
            Duration::from_millis(900)
        ]
    );
    assert_eq!(
        from_times.frames()[2].duration(),
        Duration::from_millis(100)
    );

    assert!(matches!(
        FrameSchedule::new(vec![
            ScheduledFrame::new(Duration::ZERO, Duration::from_millis(10)),
            ScheduledFrame::new(Duration::ZERO, Duration::from_millis(10)),
        ]),
        Err(FrameScheduleError::NonIncreasingPresentationTime { index: 1 })
    ));
}

#[test]
fn frame_schedule_from_times_uses_the_display_end_for_the_last_frame() {
    let schedule = FrameSchedule::from_presentation_times(
        vec![
            Duration::from_millis(500),
            Duration::from_millis(700),
            Duration::from_millis(600),
        ],
        Some(Duration::from_millis(750)),
    )
    .expect("timestamps");
    assert_eq!(schedule.origin(), Duration::from_millis(500));
    let times: Vec<Duration> = schedule
        .frames()
        .iter()
        .map(|frame| frame.presentation_time())
        .collect();
    assert_eq!(
        times,
        vec![
            Duration::ZERO,
            Duration::from_millis(100),
            Duration::from_millis(200)
        ]
    );
    assert_eq!(schedule.frames()[0].duration(), Duration::from_millis(100));
    assert_eq!(schedule.frames()[1].duration(), Duration::from_millis(100));
    assert_eq!(schedule.frames()[2].duration(), Duration::from_millis(550));
    assert_eq!(schedule.end_time(), Duration::from_millis(750));
}

#[test]
fn media_without_a_frame_schedule_reports_a_typed_selection_error() {
    let audio = MediaFacts::new()
        .with_media_type(MediaType::Audio)
        .with_duration(Duration::from_millis(250))
        .with_audio(AudioFacts::new().with_sample_rate(8000).with_channels(1));
    assert!(matches!(
        audio.select_frame(FrameSelector::First),
        Err(FrameSelectionError::NoVideo)
    ));

    let video = MediaFacts::new()
        .with_media_type(MediaType::Video)
        .with_dimensions(PixelSize(64, 64))
        .with_duration(Duration::from_millis(500));
    assert!(matches!(
        video.select_frame(FrameSelector::First),
        Err(FrameSelectionError::FrameScheduleUnavailable)
    ));

    let empty = video.with_frame_schedule(FrameSchedule::default());
    assert!(matches!(
        empty.select_frame(FrameSelector::First),
        Err(FrameSelectionError::NoDisplayableFrame)
    ));
    let range = MediaTimeRange::new(Duration::ZERO, Duration::from_millis(100)).expect("range");
    assert!(matches!(
        empty.frames_in_range(range),
        Err(FrameSelectionError::NoDisplayableFrame)
    ));
    assert!(matches!(
        FrameSchedule::default().select(FrameSelector::Ratio { basis_points: 50 }, None),
        Err(FrameSelectionError::DurationUnavailable)
    ));
    assert!(matches!(
        FrameSchedule::default().frames_in_range(range, None),
        Err(FrameSelectionError::DurationUnavailable)
    ));
}

#[test]
fn media_time_range_requires_a_positive_span() {
    assert!(matches!(
        MediaTimeRange::new(Duration::from_millis(500), Duration::from_millis(500)),
        Err(PlaybackError::InvalidRequest)
    ));
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    assert_eq!(range.duration(), Duration::from_millis(300));
    assert!(range.contains(Duration::from_millis(100)));
    assert!(range.contains(Duration::from_millis(399)));
    assert!(!range.contains(Duration::from_millis(400)));
}

#[test]
fn frame_range_starts_at_the_covering_frame_and_excludes_the_end() {
    let facts = video_facts(
        schedule(&[(0, 100), (100, 100), (200, 100), (300, 100)]),
        Duration::from_millis(400),
    );
    let range =
        MediaTimeRange::new(Duration::from_millis(150), Duration::from_millis(350)).expect("range");
    let locations = facts.frames_in_range(range).expect("frames");
    let indexes: Vec<u64> = locations.iter().map(|location| location.index()).collect();
    assert_eq!(indexes, vec![1, 2, 3]);

    let end =
        MediaTimeRange::new(Duration::from_millis(300), Duration::from_millis(400)).expect("range");
    let locations = facts.frames_in_range(end).expect("last frame");
    let indexes: Vec<u64> = locations.iter().map(|location| location.index()).collect();
    assert_eq!(indexes, vec![3]);

    let tail =
        MediaTimeRange::new(Duration::from_millis(350), Duration::from_millis(400)).expect("range");
    let locations = facts.frames_in_range(tail).expect("held last frame");
    let indexes: Vec<u64> = locations.iter().map(|location| location.index()).collect();
    assert_eq!(indexes, vec![3]);

    let outside =
        MediaTimeRange::new(Duration::from_millis(300), Duration::from_millis(401)).expect("range");
    assert!(matches!(
        facts.frames_in_range(outside),
        Err(FrameSelectionError::OutOfBounds { .. })
    ));
}

#[test]
fn fake_facts_backend_is_scripted_and_cancelable() {
    let backend = FakeMediaFactsBackend::new();
    let path = PathBuf::from("clip.mp4");
    let request = MediaFactRequest::new(path.clone(), "revision-1")
        .with_requirements(FactRequirements::new().with_frame_schedule());
    let cancel = CancellationToken::new();

    assert_eq!(
        backend.probe_facts(&request, &cancel),
        Err(PlaybackError::FileMissing)
    );

    let facts = video_facts(schedule(&[(0, 100)]), Duration::from_millis(100));
    backend.set_facts(path.clone(), facts.clone());
    assert_eq!(backend.probe_facts(&request, &cancel), Ok(facts.clone()));
    assert_eq!(backend.fact_requests().len(), 2);

    let location = facts.select_frame(FrameSelector::First).expect("first");
    let frame_request = FrameExtractionRequest::new(path, "revision-1", location, PixelSize(2, 2))
        .expect("frame request");
    let frame = backend
        .extract_frame(&frame_request, &cancel)
        .expect("fake frame");
    assert_eq!(frame.presentation_time(), Duration::ZERO);
    assert_eq!(frame.media_time(), Duration::ZERO);
    assert_eq!(frame.frame().size(), PixelSize(2, 2));
    assert_eq!(backend.frame_requests(), vec![frame_request.clone()]);

    cancel.cancel();
    assert_eq!(
        backend.probe_facts(&request, &cancel),
        Err(PlaybackError::Cancelled)
    );
    assert_eq!(
        backend.extract_frame(&frame_request, &cancel).err(),
        Some(PlaybackError::Cancelled)
    );
    assert_eq!(backend.fact_requests().len(), 2);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod real_backend {
    use std::env;
    use std::fs;
    use std::process;
    use std::sync::Arc;

    use media::playback::native_facts_backend;

    use super::*;

    fn capability_unavailable(error: &PlaybackError) -> bool {
        match error {
            PlaybackError::MissingPlugin
            | PlaybackError::UnsupportedCodec
            | PlaybackError::BackendUnavailable => true,
            PlaybackError::FileMissing
            | PlaybackError::FileChanged
            | PlaybackError::PermissionDenied
            | PlaybackError::CorruptMedia
            | PlaybackError::DeviceLost
            | PlaybackError::OutputUnavailable
            | PlaybackError::RateUnavailable
            | PlaybackError::TimedOut
            | PlaybackError::InvalidRequest
            | PlaybackError::Busy
            | PlaybackError::Cancelled
            | PlaybackError::Interrupted => false,
        }
    }

    fn backend() -> Option<Arc<dyn MediaFactsBackend>> {
        match native_facts_backend() {
            Ok(backend) => Some(backend),
            Err(error) if capability_unavailable(&error) => {
                eprintln!("skipping media facts test: native backend unavailable: {error:?}");
                None
            }
            Err(error) => panic!("native facts backend: {error:?}"),
        }
    }

    fn probe(
        backend: &dyn MediaFactsBackend,
        name: &str,
        requirements: FactRequirements,
    ) -> Option<MediaFacts> {
        let request = MediaFactRequest::new(fixture(name), "fixture-revision")
            .with_requirements(requirements);
        match backend.probe_facts(&request, &CancellationToken::new()) {
            Ok(facts) => Some(facts),
            Err(error) if capability_unavailable(&error) => {
                eprintln!("skipping media facts test for {name}: {error:?}");
                None
            }
            Err(error) => panic!("media facts for {name}: {error:?}"),
        }
    }

    fn extract(
        backend: &dyn MediaFactsBackend,
        name: &str,
        location: FrameLocation,
    ) -> Option<ExtractedFrame> {
        extract_within(backend, name, location, PixelSize(64, 64))
    }

    fn extract_within(
        backend: &dyn MediaFactsBackend,
        name: &str,
        location: FrameLocation,
        max_size: PixelSize,
    ) -> Option<ExtractedFrame> {
        let request =
            FrameExtractionRequest::new(fixture(name), "fixture-revision", location, max_size)
                .expect("frame request");
        match backend.extract_frame(&request, &CancellationToken::new()) {
            Ok(frame) => Some(frame),
            Err(error) if capability_unavailable(&error) => {
                eprintln!("skipping media frame test for {name}: {error:?}");
                None
            }
            Err(error) => panic!("frame extraction for {name}: {error:?}"),
        }
    }

    #[test]
    fn vfr_fixture_reports_schedule_and_selects_frames() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(
            backend.as_ref(),
            "vfr.mp4",
            FactRequirements::new().with_frame_schedule(),
        ) else {
            return;
        };
        assert_eq!(facts.media_type(), Some(MediaType::Video));
        assert_eq!(facts.mime_type(), Some("video/mp4"));
        assert_eq!(facts.dimensions(), Some(PixelSize(64, 64)));
        assert!(facts.frame_rate().is_some());
        let duration = facts.duration().expect("duration");
        assert!(duration.abs_diff(Duration::from_secs(1)) <= Duration::from_millis(5));
        assert!(facts.audio().is_none());

        let frame_schedule = facts.frame_schedule().expect("schedule");
        assert_eq!(frame_schedule.len(), 5);
        assert!(frame_schedule.is_variable_frame_rate());
        let times: Vec<Duration> = frame_schedule
            .frames()
            .iter()
            .map(|frame| frame.presentation_time())
            .collect();
        assert_eq!(
            times,
            vec![0, 100, 300, 400, 900]
                .into_iter()
                .map(Duration::from_millis)
                .collect::<Vec<_>>()
        );

        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 4);
        assert_eq!(last.presentation_time(), Duration::from_millis(900));
        assert_eq!(
            facts
                .select_frame(FrameSelector::At(Duration::from_millis(500)))
                .expect("held")
                .index(),
            3
        );
        assert_eq!(
            facts
                .select_frame(FrameSelector::At(Duration::from_millis(950)))
                .expect("last held")
                .index(),
            4
        );
        assert_eq!(
            facts
                .select_frame(FrameSelector::Ratio { basis_points: 5000 })
                .expect("ratio")
                .index(),
            3
        );
        assert!(matches!(
            facts.select_frame(FrameSelector::At(Duration::from_secs(1))),
            Err(FrameSelectionError::OutOfBounds { .. })
        ));

        let Some(extracted) = extract(backend.as_ref(), "vfr.mp4", last) else {
            return;
        };
        assert_eq!(extracted.frame().size(), PixelSize(64, 64));
        assert!(
            extracted
                .presentation_time()
                .abs_diff(last.presentation_time())
                <= Duration::from_millis(1)
        );
    }

    #[test]
    fn edit_list_fixture_normalizes_the_presentation_start() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(
            backend.as_ref(),
            "edit_list.mp4",
            FactRequirements::new().with_frame_schedule(),
        ) else {
            return;
        };
        let frame_schedule = facts.frame_schedule().expect("schedule");
        assert_eq!(frame_schedule.len(), 5);
        assert_eq!(
            frame_schedule.frames()[0].presentation_time(),
            Duration::ZERO
        );
        assert_eq!(
            frame_schedule.frames()[4].presentation_time(),
            Duration::from_millis(400)
        );
        assert_eq!(
            frame_schedule.frames()[4].duration(),
            Duration::from_millis(100)
        );
        assert!(!frame_schedule.is_variable_frame_rate());
        let duration = facts.duration().expect("duration");
        assert!(duration.abs_diff(Duration::from_millis(500)) <= Duration::from_millis(5));

        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 4);
        assert_eq!(
            last.media_time(),
            frame_schedule
                .origin()
                .saturating_add(last.presentation_time())
        );
        let expected_media_time = if cfg!(target_os = "macos") { 400 } else { 600 };
        assert_eq!(
            last.media_time(),
            Duration::from_millis(expected_media_time)
        );

        let Some(extracted) = extract(backend.as_ref(), "edit_list.mp4", last) else {
            return;
        };
        assert!(luma(extracted.frame()) < 20.0, "last frame is not black");
        assert!(
            extracted
                .presentation_time()
                .abs_diff(last.presentation_time())
                <= Duration::from_millis(1)
        );
        assert!(extracted.media_time().abs_diff(last.media_time()) <= Duration::from_millis(1));

        let first = facts.select_frame(FrameSelector::First).expect("first");
        let Some(extracted) = extract(backend.as_ref(), "edit_list.mp4", first) else {
            return;
        };
        assert!(luma(extracted.frame()) > 200.0, "first frame is not white");
        assert!(
            extracted
                .presentation_time()
                .abs_diff(first.presentation_time())
                <= Duration::from_millis(1)
        );
        assert!(extracted.media_time().abs_diff(first.media_time()) <= Duration::from_millis(1));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn two_cut_fixture_extracts_every_displayed_frame() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(
            backend.as_ref(),
            "two_cuts.mov",
            FactRequirements::new().with_frame_schedule(),
        ) else {
            return;
        };
        assert_eq!(facts.frame_schedule().expect("schedule").len(), 9);
        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 8);

        for index in 0..=last.index() {
            let location = facts
                .select_frame(FrameSelector::Index(index))
                .expect("displayed frame");
            let Some(extracted) = extract(backend.as_ref(), "two_cuts.mov", location) else {
                return;
            };
            assert_eq!(
                luma(extracted.frame()) > 128.0,
                index % 2 == 0,
                "frame {index} shows a neighbouring picture"
            );
        }
    }

    #[test]
    fn trailing_black_and_duplicate_frames_are_kept() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(
            backend.as_ref(),
            "trailing.mp4",
            FactRequirements::new().with_frame_schedule(),
        ) else {
            return;
        };
        let frame_schedule = facts.frame_schedule().expect("schedule");
        assert_eq!(frame_schedule.len(), 5);
        let times: Vec<Duration> = frame_schedule
            .frames()
            .iter()
            .map(|frame| frame.presentation_time())
            .collect();
        assert_eq!(
            times,
            vec![0, 100, 200, 300, 400]
                .into_iter()
                .map(Duration::from_millis)
                .collect::<Vec<_>>()
        );

        let first = facts.select_frame(FrameSelector::Index(0)).expect("first");
        let duplicate = facts
            .select_frame(FrameSelector::Index(1))
            .expect("duplicate");
        let Some(first_frame) = extract(backend.as_ref(), "trailing.mp4", first) else {
            return;
        };
        let Some(duplicate_frame) = extract(backend.as_ref(), "trailing.mp4", duplicate) else {
            return;
        };
        assert!(luma(first_frame.frame()) > 200.0);
        assert!(luma(duplicate_frame.frame()) > 200.0);
        assert_ne!(first.presentation_time(), duplicate.presentation_time());

        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 4);
        let Some(last_frame) = extract(backend.as_ref(), "trailing.mp4", last) else {
            return;
        };
        assert!(
            luma(last_frame.frame()) < 20.0,
            "trailing black frame is missing"
        );
        assert_eq!(
            facts
                .select_frame(FrameSelector::At(Duration::from_millis(450)))
                .expect("held")
                .index(),
            4
        );
        assert!(matches!(
            facts.select_frame(FrameSelector::At(Duration::from_millis(500))),
            Err(FrameSelectionError::OutOfBounds { .. })
        ));
    }

    #[test]
    fn the_last_frame_of_a_large_video_keeps_its_size_and_brightness() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(
            backend.as_ref(),
            "large_frame.mp4",
            FactRequirements::new().with_frame_schedule(),
        ) else {
            return;
        };
        assert_eq!(facts.dimensions(), Some(PixelSize(2000, 1200)));
        let last = facts.select_frame(FrameSelector::Last).expect("last");
        let Some(extracted) = extract_within(
            backend.as_ref(),
            "large_frame.mp4",
            last,
            PixelSize(MAX_FRAME_EDGE, MAX_FRAME_EDGE),
        ) else {
            return;
        };
        assert_eq!(extracted.frame().size(), PixelSize(2000, 1200));
        let brightness = luma(extracted.frame());
        assert!(
            (brightness - 128.0).abs() < 3.0,
            "the middle gray last frame has brightness {brightness}"
        );
    }

    #[test]
    fn audio_fixture_reports_audio_facts_without_video() {
        let Some(backend) = backend() else {
            return;
        };
        let Some(facts) = probe(backend.as_ref(), "tone.wav", FactRequirements::new()) else {
            return;
        };
        assert_eq!(facts.media_type(), Some(MediaType::Audio));
        assert_eq!(facts.mime_type(), Some("audio/wav"));
        assert!(facts.size_bytes().is_some_and(|size| size > 0));
        let audio = facts.audio().expect("audio");
        assert_eq!(audio.sample_rate(), Some(8000));
        assert_eq!(audio.channels(), Some(1));
        let duration = facts.duration().expect("duration");
        assert!(duration.abs_diff(Duration::from_millis(250)) <= Duration::from_millis(10));
        assert!(facts.dimensions().is_none());
        assert!(facts.frame_schedule().is_none());
        assert!(matches!(
            facts.select_frame(FrameSelector::First),
            Err(FrameSelectionError::NoVideo)
        ));
    }

    #[test]
    fn unicode_media_paths_are_probed() {
        let Some(backend) = backend() else {
            return;
        };
        let directory =
            env::temp_dir().join(format!("openflow-media-facts-{}-unicode", process::id()));
        fs::create_dir_all(&directory).expect("temporary directory");
        let path = directory.join("声音 片段 测试.wav");
        fs::copy(fixture("tone.wav"), &path).expect("fixture copy");
        let request = MediaFactRequest::new(path.clone(), "fixture-revision");
        let facts = match backend.probe_facts(&request, &CancellationToken::new()) {
            Ok(facts) => facts,
            Err(error) if capability_unavailable(&error) => {
                eprintln!("skipping unicode media path test: {error:?}");
                return;
            }
            Err(error) => panic!("media facts for unicode path: {error:?}"),
        };
        assert_eq!(facts.media_type(), Some(MediaType::Audio));
        assert_eq!(facts.mime_type(), Some("audio/wav"));
        assert!(facts.size_bytes().is_some_and(|size| size > 0));
        fs::remove_dir_all(&directory).expect("directory cleanup");
    }

    #[test]
    fn repeated_facts_are_stable_and_cancellation_is_honored() {
        let Some(backend) = backend() else {
            return;
        };
        let requirements = FactRequirements::new().with_frame_schedule();
        let Some(first) = probe(backend.as_ref(), "vfr.mp4", requirements) else {
            return;
        };
        let Some(second) = probe(backend.as_ref(), "vfr.mp4", requirements) else {
            return;
        };
        assert_eq!(first, second);

        let request = MediaFactRequest::new(fixture("vfr.mp4"), "fixture-revision")
            .with_requirements(requirements);
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            backend.probe_facts(&request, &cancel).err(),
            Some(PlaybackError::Cancelled)
        );
    }
}

#[cfg(target_os = "windows")]
#[test]
fn native_facts_backend_reports_unavailable() {
    assert!(matches!(
        media::playback::native_facts_backend(),
        Err(PlaybackError::BackendUnavailable)
    ));
}

#[test]
fn bgra_frame_encodes_an_rgba_png() {
    let frame =
        BgraFrame::new(PixelSize(2, 1), vec![10, 20, 30, 255, 40, 50, 60, 128]).expect("frame");
    let encoded = frame.encode_png().expect("png");

    let decoder = png::Decoder::new(std::io::Cursor::new(encoded));
    let mut reader = decoder.read_info().expect("png info");
    let buffer_size = reader.output_buffer_size().expect("png buffer size");
    let mut bytes = vec![0; buffer_size];
    let info = reader.next_frame(&mut bytes).expect("png frame");
    assert_eq!((info.width, info.height), (2, 1));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(
        &bytes[..info.buffer_size()],
        &[30, 20, 10, 255, 60, 50, 40, 128]
    );
}

#[test]
fn clip_request_selects_displayed_frames_and_exact_boundaries() {
    let facts = video_facts(
        schedule(&[(0, 100), (100, 200), (300, 100), (400, 500)]),
        Duration::from_millis(900),
    );
    let range =
        MediaTimeRange::new(Duration::from_millis(150), Duration::from_millis(350)).expect("range");
    let request =
        ClipMaterializationRequest::video(&facts, PathBuf::from("clip.mp4"), "revision-1", range)
            .expect("request");
    assert_eq!(request.range(), range);
    assert_eq!(
        request.content(),
        ClipContent::Video {
            first_frame: 1,
            frame_count: 2,
            has_audio: false,
        }
    );
    assert_eq!(request.clip_start(), Duration::from_millis(100));
    assert_eq!(request.clip_end(), Duration::from_millis(400));
    assert_eq!(request.clip_duration(), Duration::from_millis(300));
    assert_eq!(
        request.last_frame_presentation(),
        Duration::from_millis(300)
    );

    let shifted = video_facts(
        schedule(&[(500, 100), (600, 200), (800, 100)]),
        Duration::from_millis(900),
    );
    let shifted_range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let shifted_request = ClipMaterializationRequest::video(
        &shifted,
        PathBuf::from("shifted.mp4"),
        "revision-3",
        shifted_range,
    )
    .expect("shifted request");
    assert_eq!(shifted_request.clip_start(), Duration::from_millis(100));
    assert_eq!(shifted_request.clip_end(), Duration::from_millis(400));

    let audio_range =
        MediaTimeRange::new(Duration::from_millis(50), Duration::from_millis(150)).expect("range");
    let audio =
        ClipMaterializationRequest::audio(PathBuf::from("tone.wav"), "revision-2", audio_range);
    assert_eq!(audio.content(), ClipContent::Audio);
    assert_eq!(audio.clip_start(), Duration::from_millis(50));
    assert_eq!(audio.clip_end(), Duration::from_millis(150));
}

#[test]
fn clip_materialization_errors_have_stable_codes() {
    assert_eq!(
        ClipMaterializationError::CapabilityUnavailable
            .code()
            .as_str(),
        "media.clip_unavailable"
    );
    assert_eq!(
        ClipMaterializationError::ExactBoundaryUnavailable
            .code()
            .as_str(),
        "media.clip_exact_boundary_unavailable"
    );
}

#[test]
fn fake_clip_materializer_is_scripted_and_cancelable() {
    let materializer = FakeClipMaterializer::new();
    let path = PathBuf::from("clip.mp4");
    let range =
        MediaTimeRange::new(Duration::from_millis(100), Duration::from_millis(400)).expect("range");
    let facts = video_facts(
        schedule(&[(0, 100), (100, 200), (300, 100)]),
        Duration::from_millis(400),
    );
    let request = ClipMaterializationRequest::video(&facts, path.clone(), "revision-1", range)
        .expect("request");
    assert_eq!(
        materializer
            .materialize_clip(&request, &CancellationToken::new())
            .err(),
        Some(ClipMaterializationError::CapabilityUnavailable)
    );

    let clip = MaterializedClip::new(
        vec![1, 2, 3],
        "video/mp4",
        request.clip_start(),
        request.clip_end(),
        2,
    )
    .expect("clip");
    materializer.set_result(path.clone(), clip.clone());
    assert_eq!(
        materializer.materialize_clip(&request, &CancellationToken::new()),
        Ok(clip)
    );
    assert_eq!(
        materializer.requests(),
        vec![request.clone(), request.clone()]
    );

    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        materializer.materialize_clip(&request, &cancel).err(),
        Some(ClipMaterializationError::Cancelled)
    );

    materializer.set_error(path, ClipMaterializationError::MissingAudioTrack);
    assert_eq!(
        materializer
            .materialize_clip(&request, &CancellationToken::new())
            .err(),
        Some(ClipMaterializationError::MissingAudioTrack)
    );
}
