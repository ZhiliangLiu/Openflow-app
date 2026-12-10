use std::path::{Path, PathBuf};
use std::time::Duration;

use media::contracts::{
    AudioFacts, ExtractedFrame, FactRequirements, FakeMediaFactsBackend, FrameExtractionRequest,
    FrameLocation, FrameSchedule, FrameScheduleError, FrameSelectionError, FrameSelector,
    MediaFactRequest, MediaFacts, MediaFactsBackend, MediaKind, MediaTimeRange, ScheduledFrame,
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
        .with_kind(MediaKind::Video)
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
fn media_without_a_frame_schedule_reports_a_typed_selection_error() {
    let audio = MediaFacts::new()
        .with_kind(MediaKind::Audio)
        .with_duration(Duration::from_millis(250))
        .with_audio(AudioFacts::new().with_sample_rate(8000).with_channels(1));
    assert!(matches!(
        audio.select_frame(FrameSelector::First),
        Err(FrameSelectionError::NoVideo)
    ));

    let video = MediaFacts::new()
        .with_kind(MediaKind::Video)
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
    use std::sync::Arc;

    use media::playback::native_facts_backend;

    use super::*;

    fn backend() -> Arc<dyn MediaFactsBackend> {
        native_facts_backend().expect("native facts backend")
    }

    fn probe(
        backend: &dyn MediaFactsBackend,
        name: &str,
        requirements: FactRequirements,
    ) -> MediaFacts {
        let request = MediaFactRequest::new(fixture(name), "fixture-revision")
            .with_requirements(requirements);
        backend
            .probe_facts(&request, &CancellationToken::new())
            .expect("media facts")
    }

    fn extract(
        backend: &dyn MediaFactsBackend,
        name: &str,
        location: FrameLocation,
    ) -> ExtractedFrame {
        let request = FrameExtractionRequest::new(
            fixture(name),
            "fixture-revision",
            location,
            PixelSize(64, 64),
        )
        .expect("frame request");
        backend
            .extract_frame(&request, &CancellationToken::new())
            .expect("frame extraction")
    }

    #[test]
    fn vfr_fixture_reports_schedule_and_selects_frames() {
        let backend = backend();
        let facts = probe(
            backend.as_ref(),
            "vfr.mp4",
            FactRequirements::new().with_frame_schedule(),
        );
        assert_eq!(facts.kind(), Some(MediaKind::Video));
        assert_eq!(facts.dimensions(), Some(PixelSize(64, 64)));
        assert!(facts.frame_rate().is_some());
        let duration = facts.duration().expect("duration");
        assert!(duration.abs_diff(Duration::from_secs(1)) <= Duration::from_millis(5));
        assert!(facts.audio().is_none());

        let frame_schedule = facts.frame_schedule().expect("schedule");
        assert_eq!(frame_schedule.len(), 5);
        assert!(frame_schedule.is_variable_frame_rate());
        #[cfg(target_os = "linux")]
        {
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
        }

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

        let extracted = extract(backend.as_ref(), "vfr.mp4", last);
        assert_eq!(extracted.frame().size(), PixelSize(64, 64));
        assert_eq!(extracted.presentation_time(), last.presentation_time());
    }

    #[test]
    fn edit_list_fixture_normalizes_the_presentation_start() {
        let backend = backend();
        let facts = probe(
            backend.as_ref(),
            "edit_list.mp4",
            FactRequirements::new().with_frame_schedule(),
        );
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
        assert!(!frame_schedule.is_variable_frame_rate());
        let duration = facts.duration().expect("duration");
        assert!(duration.abs_diff(Duration::from_millis(500)) <= Duration::from_millis(5));

        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 4);
        assert_eq!(last.media_time(), Duration::from_millis(600));
        let extracted = extract(backend.as_ref(), "edit_list.mp4", last);
        assert!(luma(extracted.frame()) < 20.0, "last frame is not black");
        assert_eq!(extracted.presentation_time(), last.presentation_time());
        assert_eq!(extracted.media_time(), last.media_time());

        let first = facts.select_frame(FrameSelector::First).expect("first");
        let extracted = extract(backend.as_ref(), "edit_list.mp4", first);
        assert!(luma(extracted.frame()) > 200.0, "first frame is not white");
        assert_eq!(extracted.presentation_time(), first.presentation_time());
        assert_eq!(extracted.media_time(), first.media_time());
    }

    #[test]
    fn trailing_black_and_duplicate_frames_are_kept() {
        let backend = backend();
        let facts = probe(
            backend.as_ref(),
            "trailing.mp4",
            FactRequirements::new().with_frame_schedule(),
        );
        let frame_schedule = facts.frame_schedule().expect("schedule");
        assert_eq!(frame_schedule.len(), 5);
        #[cfg(target_os = "linux")]
        {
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
        }

        let first = facts.select_frame(FrameSelector::Index(0)).expect("first");
        let duplicate = facts
            .select_frame(FrameSelector::Index(1))
            .expect("duplicate");
        let first_frame = extract(backend.as_ref(), "trailing.mp4", first);
        let duplicate_frame = extract(backend.as_ref(), "trailing.mp4", duplicate);
        assert!(luma(first_frame.frame()) > 200.0);
        assert!(luma(duplicate_frame.frame()) > 200.0);
        assert_ne!(first.presentation_time(), duplicate.presentation_time());

        let last = facts.select_frame(FrameSelector::Last).expect("last");
        assert_eq!(last.index(), 4);
        let last_frame = extract(backend.as_ref(), "trailing.mp4", last);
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
    fn audio_fixture_reports_audio_facts_without_video() {
        let backend = backend();
        let facts = probe(backend.as_ref(), "tone.wav", FactRequirements::new());
        assert_eq!(facts.kind(), Some(MediaKind::Audio));
        assert!(
            facts
                .mime_type()
                .is_some_and(|mime| mime.starts_with("audio/"))
        );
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
    fn repeated_facts_are_stable_and_cancellation_is_honored() {
        let backend = backend();
        let requirements = FactRequirements::new().with_frame_schedule();
        let first = probe(backend.as_ref(), "vfr.mp4", requirements);
        let second = probe(backend.as_ref(), "vfr.mp4", requirements);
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
