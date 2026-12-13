use std::collections::HashSet;
use std::time::Duration;

use logging::LogConfig;
use node_graph::{FrameSample, GraphGesture, GraphPerfSink, RenderBackend};
use ui::canvas::perf::{
    CanvasPerf, HistoryKind, InteractionKind, LOG_EVENTS, PerfOperation, set_detailed,
};

#[test]
fn canvas_perf_events_survive_the_log_vocabulary() {
    let directory = tempfile::tempdir().expect("temporary log directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
            .expect("log directory permissions");
    }
    let (handle, _guard) = logging::init(
        LogConfig::new(directory.path(), "test")
            .with_stderr(false)
            .with_filter("trace")
            .with_events(LOG_EVENTS),
    )
    .expect("logging starts with the canvas perf vocabulary");
    let stream = handle.subscribe();

    set_detailed(false);
    let quiet = CanvasPerf::new();
    for _ in 0..60 {
        quiet.frame(FrameSample::new(
            1_000,
            8_000,
            4_000,
            0,
            RenderBackend::Cached,
            2,
            40,
            12,
            30,
            8,
            14,
            3,
            2,
            120,
            1.0,
            None,
        ));
    }
    let mut quiet_messages = HashSet::new();
    let mut quiet_summary = None;
    while let Some(record) = stream.try_next() {
        if record.message() == "canvas.perf_frame" {
            quiet_summary = Some(
                record
                    .fields()
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<HashSet<_>>(),
            );
        }
        quiet_messages.insert(record.message().to_owned());
    }
    assert!(quiet_messages.contains("canvas.perf_frame"));
    assert!(!quiet_messages.contains("canvas.perf_frame_detail"));
    assert!(!quiet_messages.contains("canvas.perf_frame_content"));
    let summary_fields = quiet_summary.expect("always-on frame summary");
    for field in [
        "frame_p50_us",
        "frame_p95_us",
        "frame_max_us",
        "visible_nodes",
        "culled_nodes",
        "frames_hardware",
        "frames_software",
        "frames_gpui",
        "cache_hit_pct",
        "rtree_queries",
        "layout_us",
        "measures",
    ] {
        assert!(
            summary_fields.contains(field),
            "{field} missing from {summary_fields:?}"
        );
    }

    set_detailed(true);
    let perf = CanvasPerf::new();
    perf.begin_open();
    perf.record_projection(Duration::from_millis(40), 12, 30, 4);
    perf.record_graph(Duration::from_millis(30), 12, 30, true);
    perf.record_save(Duration::from_millis(300), 5);
    perf.record_history(HistoryKind::Undo, Duration::from_millis(80), 12);
    perf.record_paste(Duration::from_millis(220), 3);
    perf.record_import(Duration::from_millis(600), 2);
    perf.record_interaction(InteractionKind::Preview, Duration::from_millis(210), 1);
    perf.gesture_started(GraphGesture::DragNodes, 1.0, 12);
    for _ in 0..60 {
        perf.frame(FrameSample::new(
            1_000,
            40_000,
            20_000,
            4_000,
            RenderBackend::Software,
            2,
            320,
            12,
            30,
            8,
            14,
            3,
            2,
            120,
            1.0,
            Some(GraphGesture::DragNodes),
        ));
    }
    perf.gesture_ended(GraphGesture::DragNodes, 320.0, 1.0, 1.4, 12);
    perf.minimap(node_graph::MinimapSample::new(400, 300, 12));
    let item = ui::design::media::frame::MediaItem::new(
        "thumbnail-fixture",
        "thumbnail fixture",
        app::AssetType::Image,
        ui::design::media::frame::MediaSource::Placeholder(
            ui::design::media::frame::MediaState::Broken,
        ),
    );
    perf.record_thumbnail(&item, None, &ui::design::media::frame::MediaState::Broken);
    perf.slow_operation(PerfOperation::Thumbnail, Duration::from_millis(900), 1);
    set_detailed(false);

    let mut messages = HashSet::new();
    while let Some(record) = stream.try_next() {
        messages.insert(record.message().to_owned());
    }
    for event in [
        "canvas.perf_frame",
        "canvas.perf_frame_detail",
        "canvas.perf_frame_content",
        "canvas.perf_gesture",
        "canvas.perf_hit_test",
        "canvas.perf_projection",
        "canvas.perf_graph",
        "canvas.perf_thumbnail_failed",
        "canvas.perf_minimap",
        "canvas.perf_open",
        "canvas.perf_save",
        "canvas.perf_history",
        "canvas.perf_paste",
        "canvas.perf_import",
        "canvas.perf_interaction",
        "canvas.perf_slow_frame",
        "canvas.perf_slow_operation",
    ] {
        assert!(
            messages.contains(event),
            "{event} missing from {messages:?}"
        );
    }

    let gesture_stream = handle.subscribe();
    perf.gesture_started(GraphGesture::Marquee, 0.5, 12);
    perf.frame(FrameSample::new(
        500,
        8_000,
        4_000,
        0,
        RenderBackend::Cached,
        2,
        30,
        12,
        30,
        8,
        14,
        0,
        1,
        40,
        0.5,
        Some(GraphGesture::Marquee),
    ));
    perf.gesture_ended(GraphGesture::Marquee, 120.0, 0.5, 0.5, 12);
    let record = gesture_stream.try_next().expect("gesture record");
    assert_eq!(record.message(), "canvas.perf_gesture");
    let fields: HashSet<&str> = record
        .fields()
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    for field in [
        "gesture_kind",
        "duration_ms",
        "frames",
        "p50_us",
        "p95_us",
        "max_us",
        "over_16",
        "over_33",
        "nodes",
        "zoom_start_milli",
        "zoom_end_milli",
    ] {
        assert!(fields.contains(field), "{field} missing from {fields:?}");
    }
}
