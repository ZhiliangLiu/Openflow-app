use std::collections::{HashMap, HashSet};
use std::time::Duration;

use logging::LogConfig;
use node_graph::{FrameSample, GraphGesture, GraphPerfSink, RenderBackend};
use ui::canvas::perf::{
    CanvasPerf, HistoryKind, InteractionKind, LOG_EVENTS, PerfOperation, set_detailed,
};

fn assert_fields(events: &HashMap<String, HashSet<String>>, event: &str, expected: &[&str]) {
    let fields = events
        .get(event)
        .unwrap_or_else(|| panic!("{event} missing from {events:?}"));
    for field in expected {
        assert!(
            fields.contains(*field),
            "{field} missing from {event}: {fields:?}"
        );
    }
}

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
    for _ in 0..21 {
        quiet.record_projection(Duration::from_millis(1), 12, 30, 4);
        quiet.record_graph(Duration::from_millis(1), 12, 30, true);
    }
    for _ in 0..61 {
        quiet.minimap(node_graph::MinimapSample::new(400, 300, 12));
    }
    let quiet_item = ui::design::media::frame::MediaItem::new(
        "quiet-thumbnail-fixture",
        "thumbnail fixture",
        app::AssetType::Image,
        ui::design::media::frame::MediaSource::Placeholder(
            ui::design::media::frame::MediaState::Loading,
        ),
    );
    quiet.record_thumbnail(
        &quiet_item,
        None,
        &ui::design::media::frame::MediaState::Ready,
    );
    quiet.record_thumbnail(
        &quiet_item,
        None,
        &ui::design::media::frame::MediaState::Broken,
    );
    quiet.gesture_started(GraphGesture::Pan, 1.0, 12);
    quiet.gesture_ended(GraphGesture::Pan, 100.0, 1.0, 1.0, 12);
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
    let mut quiet_messages: HashMap<String, usize> = HashMap::new();
    let mut quiet_fields: HashMap<String, HashSet<String>> = HashMap::new();
    while let Some(record) = stream.try_next() {
        quiet_fields
            .entry(record.message().to_owned())
            .or_default()
            .extend(record.fields().iter().map(|(name, _)| name.clone()));
        *quiet_messages
            .entry(record.message().to_owned())
            .or_default() += 1;
    }
    for (event, records) in [
        ("canvas.perf_frame", 1),
        ("canvas.perf_frame_detail", 1),
        ("canvas.perf_frame_content", 1),
        ("canvas.perf_frame_offscreen", 1),
        ("canvas.perf_frame_pacing", 1),
        ("canvas.perf_frame_phases", 1),
        ("canvas.perf_hit_test", 1),
        ("canvas.perf_projection", 2),
        ("canvas.perf_graph", 2),
        ("canvas.perf_minimap", 2),
        ("canvas.perf_thumbnail", 1),
        ("canvas.perf_thumbnail_failed", 1),
    ] {
        assert_eq!(quiet_messages.get(event), Some(&records), "{event}");
    }
    assert_fields(
        &quiet_fields,
        "canvas.perf_frame",
        &[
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
        ],
    );
    assert_fields(
        &quiet_fields,
        "canvas.perf_frame_phases",
        &[
            "offscreen_p50_us",
            "offscreen_p95_us",
            "readback_wait_p50_us",
            "readback_wait_p95_us",
            "readback_copy_p50_us",
            "readback_copy_p95_us",
            "texture_update_p50_us",
            "texture_update_p95_us",
            "layout_p50_us",
            "layout_p95_us",
            "paint_p50_us",
            "paint_p95_us",
        ],
    );
    assert_fields(
        &quiet_fields,
        "canvas.perf_frame_pacing",
        &["present_interval_p50_us", "present_interval_p95_us"],
    );
    assert_fields(
        &quiet_fields,
        "canvas.perf_frame_detail",
        &[
            "duration_us",
            "layout_us",
            "prepaint_us",
            "paint_us",
            "render_us",
            "render_backend",
            "rtree_queries",
            "rtree_us",
            "nodes",
            "visible_nodes",
            "culled_nodes",
            "measures",
        ],
    );
    assert_fields(
        &quiet_fields,
        "canvas.perf_frame_offscreen",
        &[
            "offscreen_us",
            "readback_wait_us",
            "readback_copy_us",
            "texture_update_us",
            "present_interval_us",
        ],
    );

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
        perf.frame(
            FrameSample::new(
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
            )
            .with_offscreen_timings(15_000, 9_000, 2_000, 3_000),
        );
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

    let mut events: HashMap<String, HashSet<String>> = HashMap::new();
    while let Some(record) = stream.try_next() {
        events
            .entry(record.message().to_owned())
            .or_default()
            .extend(record.fields().iter().map(|(name, _)| name.clone()));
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
            events.contains_key(event),
            "{event} missing from {events:?}"
        );
    }

    assert_fields(
        &events,
        "canvas.perf_slow_frame",
        &[
            "duration_ms",
            "threshold_ms",
            "phase",
            "slow_count",
            "slow_p50_us",
            "slow_p95_us",
            "slow_max_us",
            "offscreen_us",
            "readback_wait_us",
            "texture_update_us",
            "layout_us",
            "paint_us",
        ],
    );
    assert_fields(
        &events,
        "canvas.perf_slow_frame_scene",
        &[
            "nodes",
            "edges",
            "visible_nodes",
            "zoom_milli",
            "cards_full",
            "cards_compact",
            "cards_minimal",
            "cards_glyph",
        ],
    );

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
    let record = std::iter::from_fn(|| gesture_stream.try_next())
        .find(|record| record.message() == "canvas.perf_gesture")
        .expect("gesture record");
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
