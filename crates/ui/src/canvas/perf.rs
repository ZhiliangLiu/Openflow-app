use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::ElementId;
use logging::LogEvents;
use node_graph::{FrameSample, GraphGesture, GraphPerfSink, MinimapSample};

use crate::canvas::nodes::card_layout::CardTier;
use crate::design::media::cache::ThumbnailPresentation;
use crate::design::media::frame::{MediaItem, MediaSource, MediaState};

pub const LOG_EVENTS: LogEvents = LogEvents::new(&[
    "canvas.perf_frame",
    "canvas.perf_frame_detail",
    "canvas.perf_frame_content",
    "canvas.perf_gesture",
    "canvas.perf_hit_test",
    "canvas.perf_projection",
    "canvas.perf_graph",
    "canvas.perf_thumbnail",
    "canvas.perf_thumbnail_failed",
    "canvas.perf_minimap",
    "canvas.perf_open",
    "canvas.perf_open_read",
    "canvas.perf_save",
    "canvas.perf_save_detail",
    "canvas.perf_history",
    "canvas.perf_paste",
    "canvas.perf_import",
    "canvas.perf_interaction",
    "canvas.perf_slow_frame",
    "canvas.perf_slow_operation",
])
.with_numeric_fields(&[
    "layout_us",
    "prepaint_us",
    "paint_us",
    "render_us",
    "rtree_queries",
    "rtree_us",
    "frames_cached",
    "frames_hardware",
    "frames_software",
    "frames_gpui",
    "nodes",
    "edges",
    "visible_nodes",
    "visible_edges",
    "culled_nodes",
    "zoom_milli",
    "measures",
    "cards_full",
    "cards_compact",
    "cards_minimal",
    "cards_glyph",
    "thumbnails",
    "tier_changes",
    "text_hits",
    "text_misses",
    "gesture_kind",
    "frames",
    "frame_p50_us",
    "frame_p95_us",
    "frame_max_us",
    "cache_hit_pct",
    "render_backend",
    "p50_us",
    "p95_us",
    "max_us",
    "over_16",
    "over_33",
    "zoom_start_milli",
    "zoom_end_milli",
    "hit_tests",
    "hit_us",
    "cards_changed",
    "rebuild",
    "source_kind",
    "cache_hit",
    "reason",
    "phase",
    "threshold_ms",
    "suppressed",
    "operation",
    "encode_us",
    "write_us",
    "patches",
    "kind",
]);

const FRAME_WARN_MS: f64 = 50.0;
const SAMPLE_FRAMES: u64 = 60;
const WARN_INTERVAL: Duration = Duration::from_secs(1);
const PROJECTION_WARN_MS: f64 = 25.0;
const GRAPH_WARN_MS: f64 = 20.0;
const OPEN_WARN_MS: f64 = 500.0;
const SAVE_WARN_MS: f64 = 250.0;
const THUMBNAIL_WARN_MS: f64 = 500.0;
const HISTORY_WARN_MS: f64 = 50.0;
const PASTE_WARN_MS: f64 = 200.0;
const IMPORT_WARN_MS: f64 = 500.0;
const INTERACTION_WARN_MS: f64 = 200.0;
const GESTURE_SAMPLES: usize = 4096;

thread_local! {
    static DETAILED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) struct ScopedTimer {
    started: Instant,
}

impl ScopedTimer {
    pub(crate) fn start() -> Self {
        Self {
            started: Instant::now(),
        }
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
}

pub fn set_detailed(enabled: bool) {
    DETAILED.set(enabled);
}

pub fn detailed() -> bool {
    DETAILED.get()
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionKind {
    Inspector,
    Preview,
    ContextMenu,
}

impl InteractionKind {
    fn code(self) -> u64 {
        match self {
            Self::Inspector => 0,
            Self::Preview => 1,
            Self::ContextMenu => 2,
        }
    }

    fn threshold_ms(self) -> f64 {
        INTERACTION_WARN_MS
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    Undo,
    Redo,
}

impl HistoryKind {
    fn code(self) -> u64 {
        match self {
            Self::Undo => 0,
            Self::Redo => 1,
        }
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfOperation {
    Projection,
    Graph,
    Save,
    Thumbnail,
    Open,
    History,
    Paste,
    Import,
    Interaction,
}

impl PerfOperation {
    fn code(self) -> u64 {
        match self {
            Self::Projection => 0,
            Self::Graph => 1,
            Self::Save => 2,
            Self::Thumbnail => 3,
            Self::Open => 4,
            Self::History => 5,
            Self::Paste => 6,
            Self::Import => 7,
            Self::Interaction => 8,
        }
    }

    fn threshold_ms(self) -> f64 {
        match self {
            Self::Projection => PROJECTION_WARN_MS,
            Self::Graph => GRAPH_WARN_MS,
            Self::Save => SAVE_WARN_MS,
            Self::Thumbnail => THUMBNAIL_WARN_MS,
            Self::Open => OPEN_WARN_MS,
            Self::History => HISTORY_WARN_MS,
            Self::Paste => PASTE_WARN_MS,
            Self::Import => IMPORT_WARN_MS,
            Self::Interaction => INTERACTION_WARN_MS,
        }
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewportGesture {
    Pan,
    ZoomWheel,
    ZoomPinch,
}

impl ViewportGesture {
    fn code(self) -> u64 {
        match self {
            Self::Pan => 0,
            Self::ZoomWheel => 1,
            Self::ZoomPinch => 2,
        }
    }
}

fn gesture_code(gesture: GraphGesture) -> u64 {
    match gesture {
        GraphGesture::Pan => 0,
        GraphGesture::ZoomWheel => 1,
        GraphGesture::ZoomPinch => 2,
        GraphGesture::DragNodes => 3,
        GraphGesture::Marquee => 4,
        GraphGesture::Resize => 5,
        GraphGesture::Connect => 6,
        _ => 7,
    }
}

fn milli(value: f32) -> u64 {
    if value.is_finite() && value > 0.0 {
        (f64::from(value) * 1000.0).round().min(u64::MAX as f64) as u64
    } else {
        0
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Percentiles {
    p50: u64,
    p95: u64,
    max: u64,
    over_16: u64,
    over_33: u64,
}

fn percentiles(samples: &[u64]) -> Percentiles {
    if samples.is_empty() {
        return Percentiles::default();
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let position = |fraction: f64| ((sorted.len() as f64 - 1.0) * fraction).ceil() as usize;
    Percentiles {
        p50: sorted.get(position(0.50)).copied().unwrap_or_default(),
        p95: sorted.get(position(0.95)).copied().unwrap_or_default(),
        max: sorted.last().copied().unwrap_or_default(),
        over_16: samples.iter().filter(|sample| **sample > 16_700).count() as u64,
        over_33: samples.iter().filter(|sample| **sample > 33_000).count() as u64,
    }
}

struct WarnEntry {
    last: Instant,
    suppressed: u64,
}

#[derive(Default)]
struct RateLimiter {
    entries: HashMap<u64, WarnEntry>,
}

impl RateLimiter {
    fn allow(&mut self, key: u64, now: Instant) -> Option<u64> {
        match self.entries.get_mut(&key) {
            Some(entry) if now.saturating_duration_since(entry.last) < WARN_INTERVAL => {
                entry.suppressed = entry.suppressed.saturating_add(1);
                None
            }
            Some(entry) => {
                let suppressed = std::mem::take(&mut entry.suppressed);
                entry.last = now;
                Some(suppressed)
            }
            None => {
                self.entries.insert(
                    key,
                    WarnEntry {
                        last: now,
                        suppressed: 0,
                    },
                );
                Some(0)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FrameCounters {
    cards_full: u64,
    cards_compact: u64,
    cards_minimal: u64,
    cards_glyph: u64,
    tier_changes: u64,
    text_hits: u64,
    text_misses: u64,
    thumbnails: u64,
}

impl FrameCounters {
    fn add(&mut self, other: &Self) {
        self.cards_full = self.cards_full.saturating_add(other.cards_full);
        self.cards_compact = self.cards_compact.saturating_add(other.cards_compact);
        self.cards_minimal = self.cards_minimal.saturating_add(other.cards_minimal);
        self.cards_glyph = self.cards_glyph.saturating_add(other.cards_glyph);
        self.tier_changes = self.tier_changes.saturating_add(other.tier_changes);
        self.text_hits = self.text_hits.saturating_add(other.text_hits);
        self.text_misses = self.text_misses.saturating_add(other.text_misses);
        self.thumbnails = self.thumbnails.saturating_add(other.thumbnails);
    }
}

#[derive(Default)]
struct FrameWindow {
    frames: u64,
    frame_us: Vec<u64>,
    layout_us: u64,
    prepaint_us: u64,
    paint_us: u64,
    render_us: u64,
    rtree_queries: u64,
    rtree_us: u64,
    frames_cached: u64,
    frames_hardware: u64,
    frames_software: u64,
    frames_gpui: u64,
    nodes: u64,
    visible_nodes: u64,
    culled_nodes: u64,
    measures: u64,
    counters: FrameCounters,
}

impl FrameWindow {
    fn record(&mut self, sample: &FrameSample, counters: &FrameCounters) {
        self.frames = self.frames.saturating_add(1);
        if self.frame_us.len() < SAMPLE_FRAMES as usize {
            self.frame_us
                .push(sample.prepaint_us().saturating_add(sample.paint_us()));
        }
        self.layout_us = self.layout_us.max(sample.layout_us());
        self.prepaint_us = self.prepaint_us.max(sample.prepaint_us());
        self.paint_us = self.paint_us.max(sample.paint_us());
        self.render_us = self.render_us.max(sample.render_us());
        self.rtree_queries = self
            .rtree_queries
            .saturating_add(u64::from(sample.rtree_queries()));
        self.rtree_us = self.rtree_us.max(sample.rtree_us());
        match sample.render_backend() {
            node_graph::RenderBackend::Cached => {
                self.frames_cached = self.frames_cached.saturating_add(1);
            }
            node_graph::RenderBackend::Hardware => {
                self.frames_hardware = self.frames_hardware.saturating_add(1);
            }
            node_graph::RenderBackend::Software => {
                self.frames_software = self.frames_software.saturating_add(1);
            }
            node_graph::RenderBackend::Gpui => {
                self.frames_gpui = self.frames_gpui.saturating_add(1);
            }
            _ => {}
        }
        self.nodes = sample.nodes() as u64;
        self.visible_nodes = sample.visible_nodes() as u64;
        self.culled_nodes = self.nodes.saturating_sub(self.visible_nodes);
        self.measures = sample.measures() as u64;
        self.counters.add(counters);
    }

    fn cache_hit_pct(&self) -> u64 {
        self.frames_cached
            .saturating_mul(100)
            .checked_div(self.frames)
            .unwrap_or(0)
    }
}

fn backend_code(backend: node_graph::RenderBackend) -> u64 {
    match backend {
        node_graph::RenderBackend::Cached => 0,
        node_graph::RenderBackend::Hardware => 1,
        node_graph::RenderBackend::Software => 2,
        node_graph::RenderBackend::Gpui => 3,
        _ => 4,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TierMix {
    full: u64,
    compact: u64,
    minimal: u64,
    glyph: u64,
}

impl TierMix {
    fn from_counters(counters: &FrameCounters) -> Self {
        Self {
            full: counters.cards_full,
            compact: counters.cards_compact,
            minimal: counters.cards_minimal,
            glyph: counters.cards_glyph,
        }
    }
}

struct GestureRun {
    gesture: GraphGesture,
    started: Instant,
    zoom_start: f32,
    zoom_end: f32,
    nodes: usize,
    frames: u64,
    samples: Vec<u64>,
    hit_tests: u64,
    hit_us: u64,
}

impl GestureRun {
    fn record(&mut self, sample: &FrameSample) {
        let total = sample.prepaint_us().saturating_add(sample.paint_us());
        self.frames = self.frames.saturating_add(1);
        self.hit_tests = self.hit_tests.saturating_add(u64::from(sample.hit_tests()));
        self.hit_us = self.hit_us.saturating_add(sample.hit_us());
        self.zoom_end = sample.zoom();
        if self.samples.len() < GESTURE_SAMPLES {
            self.samples.push(total);
        }
    }
}

struct ViewportRun {
    gesture: ViewportGesture,
    started: Instant,
    last_activity: Instant,
    zoom_start: f32,
    zoom_end: f32,
    nodes: usize,
    frames: u64,
    samples: Vec<u64>,
    hit_tests: u64,
    hit_us: u64,
}

impl ViewportRun {
    fn record(&mut self, sample: &FrameSample) {
        let total = sample.prepaint_us().saturating_add(sample.paint_us());
        self.frames = self.frames.saturating_add(1);
        self.hit_tests = self.hit_tests.saturating_add(u64::from(sample.hit_tests()));
        self.hit_us = self.hit_us.saturating_add(sample.hit_us());
        if self.samples.len() < GESTURE_SAMPLES {
            self.samples.push(total);
        }
    }
}

#[derive(Default)]
struct ThumbnailState {
    ready: HashMap<ElementId, ()>,
    failed: HashMap<ElementId, ()>,
}

#[derive(Default)]
struct PerfState {
    frame_count: Cell<u64>,
    frame_detail: Cell<bool>,
    frame_window: RefCell<FrameWindow>,
    counters: RefCell<FrameCounters>,
    gesture: RefCell<Option<GestureRun>>,
    viewport: RefCell<Option<ViewportRun>>,
    zoom_input: Cell<Option<(GraphGesture, Instant)>>,
    frame_limiter: RefCell<RateLimiter>,
    operation_limiter: RefCell<RateLimiter>,
    open_started: Cell<Option<Instant>>,
    press_at: Cell<Option<Instant>>,
    thumbnails: RefCell<ThumbnailState>,
}

#[derive(Clone)]
pub struct CanvasPerf {
    state: Rc<PerfState>,
}

impl Default for CanvasPerf {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasPerf {
    pub fn new() -> Self {
        Self {
            state: Rc::new(PerfState::default()),
        }
    }

    pub fn begin_open(&self) {
        self.state.open_started.set(Some(Instant::now()));
    }

    pub(crate) fn take_press(&self) -> Option<Instant> {
        self.state.press_at.take()
    }

    pub(crate) fn pointer_gesture_active(&self) -> bool {
        self.state.gesture.borrow().is_some()
    }

    pub(crate) fn viewport_idle(&self, idle: Duration) -> bool {
        let viewport = self.state.viewport.borrow();
        viewport
            .as_ref()
            .is_none_or(|run| Instant::now().saturating_duration_since(run.last_activity) >= idle)
    }

    pub(crate) fn note_viewport(&self, zoom_changed: bool, zoom: f32, nodes: usize) {
        if self.pointer_gesture_active() {
            return;
        }
        let gesture = if zoom_changed {
            match self.take_zoom_input() {
                Some(GraphGesture::ZoomPinch) => ViewportGesture::ZoomPinch,
                _ => ViewportGesture::ZoomWheel,
            }
        } else {
            ViewportGesture::Pan
        };
        let now = Instant::now();
        let mut viewport = self.state.viewport.borrow_mut();
        let extend = viewport.as_ref().is_some_and(|run| {
            run.gesture == gesture
                && now.saturating_duration_since(run.last_activity) < Duration::from_secs(1)
        });
        if extend && let Some(run) = viewport.as_mut() {
            run.last_activity = now;
            run.zoom_end = zoom;
            return;
        }
        if let Some(run) = viewport.take() {
            log_gesture(
                run.gesture.code(),
                now.saturating_duration_since(run.started),
                run.zoom_start,
                run.zoom_end,
                run.nodes,
                &run.samples,
                run.frames,
                run.hit_tests,
                run.hit_us,
            );
        }
        *viewport = Some(ViewportRun {
            gesture,
            started: now,
            last_activity: now,
            zoom_start: zoom,
            zoom_end: zoom,
            nodes,
            frames: 0,
            samples: Vec::new(),
            hit_tests: 0,
            hit_us: 0,
        });
    }

    pub(crate) fn flush_viewport(&self) {
        let Some(run) = self.state.viewport.borrow_mut().take() else {
            return;
        };
        log_gesture(
            run.gesture.code(),
            run.last_activity.saturating_duration_since(run.started),
            run.zoom_start,
            run.zoom_end,
            run.nodes,
            &run.samples,
            run.frames,
            run.hit_tests,
            run.hit_us,
        );
    }

    fn take_zoom_input(&self) -> Option<GraphGesture> {
        let (gesture, at) = self.state.zoom_input.take()?;
        (at.elapsed() < Duration::from_millis(100)).then_some(gesture)
    }
    pub(crate) fn card_painted(&self, tier: CardTier) {
        let mut counters = self.state.counters.borrow_mut();
        match tier {
            CardTier::Full => counters.cards_full = counters.cards_full.saturating_add(1),
            CardTier::Compact => counters.cards_compact = counters.cards_compact.saturating_add(1),
            CardTier::Minimal => counters.cards_minimal = counters.cards_minimal.saturating_add(1),
            CardTier::Glyph => counters.cards_glyph = counters.cards_glyph.saturating_add(1),
        }
    }

    pub(crate) fn tier_changed(&self) {
        if !detailed() {
            return;
        }
        let mut counters = self.state.counters.borrow_mut();
        counters.tier_changes = counters.tier_changes.saturating_add(1);
    }

    pub(crate) fn text_layout(&self, cache_hit: bool) {
        if !detailed() {
            return;
        }
        let mut counters = self.state.counters.borrow_mut();
        if cache_hit {
            counters.text_hits = counters.text_hits.saturating_add(1);
        } else {
            counters.text_misses = counters.text_misses.saturating_add(1);
        }
    }

    pub(crate) fn thumbnail_painted(&self) {
        if !detailed() {
            return;
        }
        let mut counters = self.state.counters.borrow_mut();
        counters.thumbnails = counters.thumbnails.saturating_add(1);
    }

    pub fn record_projection(
        &self,
        duration: Duration,
        cards: usize,
        edges: usize,
        cards_changed: usize,
    ) {
        if detailed() {
            logging::debug!(
                target: "canvas::perf",
                duration_ms = millis(duration),
                nodes = cards as u64,
                edges = edges as u64,
                cards_changed = cards_changed as u64,
                "canvas.perf_projection"
            );
        }
        self.warn_operation(PerfOperation::Projection, duration, cards as u64);
    }

    pub fn record_graph(&self, duration: Duration, nodes: usize, edges: usize, rebuild: bool) {
        if detailed() {
            logging::debug!(
                target: "canvas::perf",
                duration_ms = millis(duration),
                nodes = nodes as u64,
                edges = edges as u64,
                rebuild = u64::from(rebuild),
                "canvas.perf_graph"
            );
        }
        self.warn_operation(PerfOperation::Graph, duration, nodes as u64);
    }

    pub(crate) fn record_open(&self, duration: Duration, nodes: usize, edges: usize) {
        logging::info!(
            target: "canvas::perf",
            duration_ms = millis(duration),
            nodes = nodes as u64,
            edges = edges as u64,
            "canvas.perf_open"
        );
        self.warn_operation(PerfOperation::Open, duration, nodes as u64);
    }

    pub fn record_save(&self, duration: Duration, patches: usize) {
        logging::info!(
            target: "canvas::perf",
            duration_ms = millis(duration),
            patches = patches as u64,
            "canvas.perf_save"
        );
        self.warn_operation(PerfOperation::Save, duration, patches as u64);
    }

    pub fn record_history(&self, kind: HistoryKind, duration: Duration, nodes: usize) {
        logging::info!(
            target: "canvas::perf",
            kind = kind.code(),
            duration_ms = millis(duration),
            nodes = nodes as u64,
            "canvas.perf_history"
        );
        self.warn_operation(PerfOperation::History, duration, nodes as u64);
    }

    pub fn record_paste(&self, duration: Duration, nodes: usize) {
        logging::info!(
            target: "canvas::perf",
            duration_ms = millis(duration),
            nodes = nodes as u64,
            "canvas.perf_paste"
        );
        self.warn_operation(PerfOperation::Paste, duration, nodes as u64);
    }

    pub fn record_import(&self, duration: Duration, count: usize) {
        logging::info!(
            target: "canvas::perf",
            duration_ms = millis(duration),
            count = count as u64,
            "canvas.perf_import"
        );
        self.warn_operation(PerfOperation::Import, duration, count as u64);
    }

    pub fn record_interaction(&self, kind: InteractionKind, duration: Duration, nodes: usize) {
        logging::info!(
            target: "canvas::perf",
            kind = kind.code(),
            duration_ms = millis(duration),
            nodes = nodes as u64,
            "canvas.perf_interaction"
        );
        if millis(duration) > kind.threshold_ms() {
            self.warn_operation(PerfOperation::Interaction, duration, nodes as u64);
        }
    }

    pub fn record_thumbnail(
        &self,
        item: &MediaItem,
        presentation: Option<&ThumbnailPresentation>,
        state: &MediaState,
    ) {
        let id = item.id();
        let source_kind = source_kind(item.source());
        let mut thumbnails = self.state.thumbnails.borrow_mut();
        match state {
            MediaState::Ready => {
                if thumbnails.ready.contains_key(id) {
                    return;
                }
                thumbnails.failed.remove(id);
                thumbnails.ready.insert(id.clone(), ());
                let decode_latency = presentation.and_then(decode_latency);
                let duration = decode_latency.unwrap_or_default();
                let bytes = presentation
                    .and_then(ThumbnailPresentation::image_metadata)
                    .map_or(0, |metadata| {
                        let (width, height) = metadata.dimensions();
                        u64::from(width)
                            .saturating_mul(u64::from(height))
                            .saturating_mul(4)
                    });
                if detailed() {
                    logging::debug!(
                        target: "canvas::perf",
                        duration_ms = millis(duration),
                        bytes = bytes,
                        source_kind = source_kind,
                        cache_hit = u64::from(decode_latency.is_none()),
                        "canvas.perf_thumbnail"
                    );
                }
                self.warn_operation(PerfOperation::Thumbnail, duration, 1);
            }
            MediaState::Loading => {
                thumbnails.ready.remove(id);
                thumbnails.failed.remove(id);
            }
            MediaState::PosterUnavailable
            | MediaState::Broken
            | MediaState::Missing
            | MediaState::Unsupported(_)
            | MediaState::TooLarge
            | MediaState::NoPermission
            | MediaState::RemoteBlocked => {
                thumbnails.ready.remove(id);
                if thumbnails.failed.contains_key(id) {
                    return;
                }
                thumbnails.failed.insert(id.clone(), ());
                if detailed() {
                    logging::warn!(
                        target: "canvas::perf",
                        source_kind = source_kind,
                        reason = state_code(state),
                        "canvas.perf_thumbnail_failed"
                    );
                }
            }
        }
    }

    pub fn slow_operation(&self, operation: PerfOperation, duration: Duration, count: u64) {
        self.warn_operation(operation, duration, count);
    }

    fn warn_operation(&self, operation: PerfOperation, duration: Duration, count: u64) {
        let duration_ms = millis(duration);
        if duration_ms <= operation.threshold_ms() {
            return;
        }
        let now = Instant::now();
        let Some(suppressed) = self
            .state
            .operation_limiter
            .borrow_mut()
            .allow(operation.code(), now)
        else {
            return;
        };
        logging::warn!(
            target: "canvas::perf",
            operation = operation.code(),
            duration_ms = duration_ms,
            threshold_ms = operation.threshold_ms(),
            count = count,
            suppressed = suppressed,
            "canvas.perf_slow_operation"
        );
    }

    fn warn_frame(&self, sample: &FrameSample, counters: &FrameCounters) {
        let duration_ms = millis(Duration::from_micros(
            sample.prepaint_us().saturating_add(sample.paint_us()),
        ));
        if duration_ms <= FRAME_WARN_MS {
            return;
        }
        let phase = if sample.layout_us() >= sample.prepaint_us().saturating_sub(sample.layout_us())
            && sample.layout_us() >= sample.paint_us()
        {
            0
        } else if sample.prepaint_us() >= sample.paint_us() {
            1
        } else {
            2
        };
        let now = Instant::now();
        let Some(suppressed) = self.state.frame_limiter.borrow_mut().allow(0, now) else {
            return;
        };
        let tier_mix = TierMix::from_counters(counters);
        logging::warn!(
            target: "canvas::perf",
            duration_ms = duration_ms,
            threshold_ms = FRAME_WARN_MS,
            phase = phase,
            nodes = sample.nodes() as u64,
            edges = sample.edges() as u64,
            visible_nodes = sample.visible_nodes() as u64,
            zoom_milli = milli(sample.zoom()),
            cards_full = tier_mix.full,
            cards_compact = tier_mix.compact,
            cards_minimal = tier_mix.minimal,
            cards_glyph = tier_mix.glyph,
            suppressed = suppressed,
            "canvas.perf_slow_frame"
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the summary carries one value per gesture field"
)]
fn log_gesture(
    gesture: u64,
    duration: Duration,
    zoom_start: f32,
    zoom_end: f32,
    nodes: usize,
    samples: &[u64],
    frames: u64,
    hit_tests: u64,
    hit_us: u64,
) {
    let percentiles = percentiles(samples);
    logging::info!(
        target: "canvas::perf",
        gesture_kind = gesture,
        duration_ms = millis(duration),
        frames = frames,
        p50_us = percentiles.p50,
        p95_us = percentiles.p95,
        max_us = percentiles.max,
        over_16 = percentiles.over_16,
        over_33 = percentiles.over_33,
        nodes = nodes as u64,
        zoom_start_milli = milli(zoom_start),
        zoom_end_milli = milli(zoom_end),
        "canvas.perf_gesture"
    );
    if detailed() {
        logging::debug!(
            target: "canvas::perf",
            gesture_kind = gesture,
            hit_tests = hit_tests,
            hit_us = hit_us,
            "canvas.perf_hit_test"
        );
    }
}

fn source_kind(source: &MediaSource) -> u64 {
    match source {
        MediaSource::Placeholder(_) => 0,
        MediaSource::Encoded(_) => 1,
        MediaSource::Asset(_) => 2,
        MediaSource::ProjectFile(_) => 3,
        MediaSource::LocalFile(_) => 4,
    }
}

fn decode_latency(presentation: &ThumbnailPresentation) -> Option<Duration> {
    let visible_since = presentation.visible_since()?;
    let ready_at = presentation.ready_at()?;
    ready_at.checked_duration_since(visible_since)
}

fn state_code(state: &MediaState) -> u64 {
    match state {
        MediaState::Loading => 0,
        MediaState::Ready => 1,
        MediaState::PosterUnavailable => 2,
        MediaState::Broken => 3,
        MediaState::Missing => 4,
        MediaState::Unsupported(_) => 5,
        MediaState::TooLarge => 6,
        MediaState::NoPermission => 7,
        MediaState::RemoteBlocked => 8,
    }
}

impl GraphPerfSink for CanvasPerf {
    fn detailed(&self) -> bool {
        detailed()
    }

    fn frame(&self, sample: FrameSample) {
        let counters = std::mem::take(&mut *self.state.counters.borrow_mut());
        if let Some(run) = self.state.gesture.borrow_mut().as_mut() {
            run.record(&sample);
        }
        if let Some(run) = self.state.viewport.borrow_mut().as_mut() {
            run.record(&sample);
        }
        self.warn_frame(&sample, &counters);
        let frame_count = self.state.frame_count.get().saturating_add(1);
        self.state.frame_count.set(frame_count);
        if let Some(started) = self.state.open_started.take() {
            self.record_open(started.elapsed(), sample.nodes(), sample.edges());
        }
        let detailed = detailed();
        if self.state.frame_detail.get() != detailed {
            *self.state.frame_window.borrow_mut() = FrameWindow::default();
            self.state.frame_detail.set(detailed);
        }
        self.state
            .frame_window
            .borrow_mut()
            .record(&sample, &counters);
        if detailed {
            logging::trace!(
                target: "canvas::perf",
                duration_us = sample.prepaint_us().saturating_add(sample.paint_us()),
                layout_us = sample.layout_us(),
                prepaint_us = sample.prepaint_us(),
                paint_us = sample.paint_us(),
                render_us = sample.render_us(),
                render_backend = backend_code(sample.render_backend()),
                rtree_queries = u64::from(sample.rtree_queries()),
                rtree_us = sample.rtree_us(),
                nodes = sample.nodes() as u64,
                visible_nodes = sample.visible_nodes() as u64,
                culled_nodes = (sample.nodes() as u64)
                    .saturating_sub(sample.visible_nodes() as u64),
                measures = sample.measures() as u64,
                "canvas.perf_frame_detail"
            );
        }
        if frame_count.is_multiple_of(SAMPLE_FRAMES) {
            let window = std::mem::take(&mut *self.state.frame_window.borrow_mut());
            let frames = percentiles(&window.frame_us);
            logging::info!(
                target: "canvas::perf",
                frame_p50_us = frames.p50,
                frame_p95_us = frames.p95,
                frame_max_us = frames.max,
                visible_nodes = window.visible_nodes,
                culled_nodes = window.culled_nodes,
                frames_hardware = window.frames_hardware,
                frames_software = window.frames_software,
                frames_gpui = window.frames_gpui,
                cache_hit_pct = window.cache_hit_pct(),
                rtree_queries = window.rtree_queries,
                layout_us = window.layout_us,
                measures = window.measures,
                "canvas.perf_frame"
            );
            if detailed {
                let tier_mix = TierMix::from_counters(&window.counters);
                logging::trace!(
                    target: "canvas::perf",
                    cards_full = tier_mix.full,
                    cards_compact = tier_mix.compact,
                    cards_minimal = tier_mix.minimal,
                    cards_glyph = tier_mix.glyph,
                    prepaint_us = window.prepaint_us,
                    paint_us = window.paint_us,
                    render_us = window.render_us,
                    rtree_us = window.rtree_us,
                    thumbnails = window.counters.thumbnails,
                    tier_changes = window.counters.tier_changes,
                    text_hits = window.counters.text_hits,
                    text_misses = window.counters.text_misses,
                    "canvas.perf_frame_content"
                );
            }
        }
    }

    fn gesture_started(&self, gesture: GraphGesture, zoom: f32, nodes: usize) {
        self.flush_viewport();
        if let Some(run) = self.state.gesture.borrow_mut().take() {
            log_gesture(
                gesture_code(run.gesture),
                run.started.elapsed(),
                run.zoom_start,
                run.zoom_end,
                run.nodes,
                &run.samples,
                run.frames,
                run.hit_tests,
                run.hit_us,
            );
        }
        *self.state.gesture.borrow_mut() = Some(GestureRun {
            gesture,
            started: Instant::now(),
            zoom_start: zoom,
            zoom_end: zoom,
            nodes,
            frames: 0,
            samples: Vec::new(),
            hit_tests: 0,
            hit_us: 0,
        });
    }

    fn gesture_ended(
        &self,
        gesture: GraphGesture,
        duration_ms: f64,
        zoom_start: f32,
        zoom_end: f32,
        nodes: usize,
    ) {
        let run = self.state.gesture.borrow_mut().take();
        let (samples, frames, hit_tests, hit_us) = run
            .filter(|run| run.gesture == gesture)
            .map(|run| (run.samples, run.frames, run.hit_tests, run.hit_us))
            .unwrap_or_default();
        let duration = if duration_ms.is_finite() && duration_ms > 0.0 {
            Duration::from_secs_f64(duration_ms / 1000.0)
        } else {
            Duration::ZERO
        };
        log_gesture(
            gesture_code(gesture),
            duration,
            zoom_start,
            zoom_end,
            nodes,
            &samples,
            frames,
            hit_tests,
            hit_us,
        );
    }

    fn minimap(&self, sample: MinimapSample) {
        if !detailed() {
            return;
        }
        logging::debug!(
            target: "canvas::perf",
            prepaint_us = sample.prepaint_us(),
            paint_us = sample.paint_us(),
            nodes = sample.nodes() as u64,
            "canvas.perf_minimap"
        );
    }

    fn pointer_pressed(&self) {
        self.state.press_at.set(Some(Instant::now()));
    }

    fn zoom_input(&self, gesture: GraphGesture) {
        self.state.zoom_input.set(Some((gesture, Instant::now())));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_kit::RenderImage;
    use node_graph::GraphPerfSink;

    use super::{
        CanvasPerf, FrameCounters, FrameWindow, Percentiles, PerfOperation, RateLimiter,
        decode_latency, percentiles,
    };
    use crate::design::media::cache::ThumbnailPresentation;
    use crate::design::media::frame::{MediaItem, MediaSource, MediaState};

    fn thumbnail_item() -> MediaItem {
        MediaItem::new(
            "thumbnail",
            "thumbnail.png",
            app::AssetType::Image,
            MediaSource::Placeholder(MediaState::Loading),
        )
    }

    fn thumbnail_presentation(
        visible_since: Option<Instant>,
        ready_at: Option<Instant>,
    ) -> ThumbnailPresentation {
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        ThumbnailPresentation::extracted(image, 1, 1).with_timing(visible_since, ready_at)
    }

    fn thumbnail_warned(perf: &CanvasPerf) -> bool {
        perf.state
            .operation_limiter
            .borrow_mut()
            .allow(PerfOperation::Thumbnail.code(), Instant::now())
            .is_none()
    }

    #[test]
    fn thumbnail_latency_needs_a_decode_finished_after_visibility() {
        let visible = Instant::now();
        let ready = visible + Duration::from_millis(40);
        let latency = |visible, ready| decode_latency(&thumbnail_presentation(visible, ready));
        assert_eq!(
            latency(Some(visible), Some(ready)),
            Some(Duration::from_millis(40))
        );
        assert_eq!(latency(Some(visible), Some(visible)), Some(Duration::ZERO));
        assert_eq!(latency(Some(ready), Some(visible)), None);
        assert_eq!(latency(Some(visible), None), None);
        assert_eq!(latency(None, Some(ready)), None);
    }

    #[test]
    fn thumbnail_warning_follows_presentation_times() {
        let item = thumbnail_item();
        let visible = Instant::now();
        let slow = visible + Duration::from_secs(60);
        for (ready_at, warned) in [(Some(slow), true), (Some(visible), false), (None, false)] {
            let perf = CanvasPerf::new();
            perf.record_thumbnail(&item, None, &MediaState::Loading);
            let presentation = thumbnail_presentation(Some(visible), ready_at);
            perf.record_thumbnail(&item, Some(&presentation), &MediaState::Ready);
            assert_eq!(thumbnail_warned(&perf), warned);
        }
    }

    #[test]
    fn thumbnail_transitions_keep_one_deduplication_entry() {
        let perf = CanvasPerf::new();
        let item = thumbnail_item();
        for (state, ready, failed) in [
            (MediaState::Loading, 0, 0),
            (MediaState::Broken, 0, 1),
            (MediaState::Broken, 0, 1),
            (MediaState::Ready, 1, 0),
            (MediaState::Ready, 1, 0),
            (MediaState::Missing, 0, 1),
            (MediaState::Loading, 0, 0),
        ] {
            perf.record_thumbnail(&item, None, &state);
            let thumbnails = perf.state.thumbnails.borrow();
            assert_eq!(thumbnails.ready.len(), ready);
            assert_eq!(thumbnails.failed.len(), failed);
        }
    }

    #[test]
    fn percentiles_over_a_frame_series() {
        let samples: Vec<u64> = (1..=100).map(|value| value * 400).collect();
        let result = percentiles(&samples);
        assert_eq!(result.p50, 20_400);
        assert_eq!(result.p95, 38_400);
        assert_eq!(result.max, 40_000);
        assert_eq!(result.over_16, 59);
        assert_eq!(result.over_33, 18);
    }

    #[test]
    fn slow_warnings_rate_limit_and_report_suppressed_count() {
        let mut limiter = RateLimiter::default();
        let start = Instant::now();
        assert_eq!(limiter.allow(0, start), Some(0));
        assert_eq!(limiter.allow(0, start + Duration::from_millis(100)), None);
        assert_eq!(limiter.allow(0, start + Duration::from_millis(200)), None);
        assert_eq!(
            limiter.allow(0, start + Duration::from_millis(1500)),
            Some(2)
        );
        assert_eq!(
            limiter.allow(0, start + Duration::from_millis(2600)),
            Some(0)
        );
    }

    #[test]
    fn frame_window_keeps_peaks_and_last_frame_counts() {
        let mut window = FrameWindow::default();
        let counters = FrameCounters {
            cards_full: 3,
            ..Default::default()
        };
        window.record(&frame_sample(100, 2_000, 3_000, 10, 20, 6, 8), &counters);
        window.record(&frame_sample(200, 1_000, 4_000, 12, 22, 7, 9), &counters);
        assert_eq!(window.layout_us, 200);
        assert_eq!(window.prepaint_us, 2_000);
        assert_eq!(window.paint_us, 4_000);
        assert_eq!(window.nodes, 12);
        assert_eq!(window.visible_nodes, 7);
        assert_eq!(window.culled_nodes, 5);
        assert_eq!(window.counters.cards_full, 6);
    }

    #[test]
    fn frame_window_attributes_render_backend_and_spatial_queries() {
        let mut window = FrameWindow::default();
        let counters = FrameCounters::default();
        window.record(
            &node_graph::FrameSample::new(
                0,
                0,
                0,
                2_500,
                node_graph::RenderBackend::Software,
                2,
                300,
                10,
                20,
                6,
                8,
                0,
                0,
                0,
                1.0,
                None,
            ),
            &counters,
        );
        window.record(
            &node_graph::FrameSample::new(
                0,
                0,
                0,
                0,
                node_graph::RenderBackend::Cached,
                2,
                250,
                10,
                20,
                6,
                8,
                0,
                0,
                0,
                1.0,
                None,
            ),
            &counters,
        );
        assert_eq!(window.render_us, 2_500);
        assert_eq!(window.rtree_queries, 4);
        assert_eq!(window.rtree_us, 300);
        assert_eq!(window.frames_software, 1);
        assert_eq!(window.frames_cached, 1);
    }

    #[test]
    fn empty_series_has_zero_percentiles() {
        assert_eq!(percentiles(&[]), Percentiles::default());
    }

    #[test]
    fn frame_window_reports_cache_hit_rate_and_backend_mix() {
        let mut window = FrameWindow::default();
        let counters = FrameCounters::default();
        for backend in [
            node_graph::RenderBackend::Cached,
            node_graph::RenderBackend::Cached,
            node_graph::RenderBackend::Hardware,
            node_graph::RenderBackend::Software,
        ] {
            window.record(
                &node_graph::FrameSample::new(
                    200, 1_000, 500, 0, backend, 2, 300, 10, 20, 6, 8, 0, 0, 0, 1.0, None,
                ),
                &counters,
            );
        }
        assert_eq!(window.frames, 4);
        assert_eq!(window.frames_cached, 2);
        assert_eq!(window.frames_hardware, 1);
        assert_eq!(window.frames_software, 1);
        assert_eq!(window.cache_hit_pct(), 50);
        assert_eq!(window.frame_us, vec![1_500, 1_500, 1_500, 1_500]);
    }

    #[test]
    fn gesture_summary_records_accumulated_frames() {
        let perf = CanvasPerf::new();
        perf.gesture_started(node_graph::GraphGesture::DragNodes, 1.0, 4);
        perf.frame(frame_sample(500, 8_000, 10_000, 100, 200, 40, 80));
        perf.frame(frame_sample(300, 18_000, 5_000, 100, 200, 40, 80));
        perf.gesture_ended(node_graph::GraphGesture::DragNodes, 240.0, 1.0, 1.2, 4);
        assert!(!perf.pointer_gesture_active());
    }

    fn frame_sample(
        layout_us: u64,
        prepaint_us: u64,
        paint_us: u64,
        nodes: usize,
        edges: usize,
        visible_nodes: usize,
        visible_edges: usize,
    ) -> node_graph::FrameSample {
        node_graph::FrameSample::new(
            layout_us,
            prepaint_us,
            paint_us,
            0,
            node_graph::RenderBackend::Cached,
            0,
            0,
            nodes,
            edges,
            visible_nodes,
            visible_edges,
            0,
            0,
            0,
            1.0,
            None,
        )
    }
}
