use std::time::Instant;

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphGesture {
    Pan,
    DragNodes,
    Marquee,
    Resize,
    Connect,
    ZoomWheel,
    ZoomPinch,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderBackend {
    #[default]
    Cached,
    Hardware,
    Software,
    Gpui,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameSample {
    pub(crate) layout_us: u64,
    pub(crate) prepaint_us: u64,
    pub(crate) paint_us: u64,
    pub(crate) render_us: u64,
    pub(crate) render_backend: RenderBackend,
    pub(crate) rtree_queries: u32,
    pub(crate) rtree_us: u64,
    pub(crate) nodes: usize,
    pub(crate) edges: usize,
    pub(crate) visible_nodes: usize,
    pub(crate) visible_edges: usize,
    pub(crate) measures: u32,
    pub(crate) hit_tests: u32,
    pub(crate) hit_us: u64,
    pub(crate) zoom: f32,
    pub(crate) gesture: Option<GraphGesture>,
    pub(crate) offscreen_us: u64,
    pub(crate) readback_wait_us: u64,
    pub(crate) readback_copy_us: u64,
    pub(crate) texture_update_us: u64,
}

impl FrameSample {
    #[expect(
        clippy::too_many_arguments,
        reason = "the sample carries one value per measured frame field"
    )]
    pub fn new(
        layout_us: u64,
        prepaint_us: u64,
        paint_us: u64,
        render_us: u64,
        render_backend: RenderBackend,
        rtree_queries: u32,
        rtree_us: u64,
        nodes: usize,
        edges: usize,
        visible_nodes: usize,
        visible_edges: usize,
        measures: u32,
        hit_tests: u32,
        hit_us: u64,
        zoom: f32,
        gesture: Option<GraphGesture>,
    ) -> Self {
        Self {
            layout_us,
            prepaint_us,
            paint_us,
            render_us,
            render_backend,
            rtree_queries,
            rtree_us,
            nodes,
            edges,
            visible_nodes,
            visible_edges,
            measures,
            hit_tests,
            hit_us,
            zoom,
            gesture,
            offscreen_us: 0,
            readback_wait_us: 0,
            readback_copy_us: 0,
            texture_update_us: 0,
        }
    }

    pub fn with_offscreen_timings(
        mut self,
        offscreen_us: u64,
        readback_wait_us: u64,
        readback_copy_us: u64,
        texture_update_us: u64,
    ) -> Self {
        self.offscreen_us = offscreen_us;
        self.readback_wait_us = readback_wait_us;
        self.readback_copy_us = readback_copy_us;
        self.texture_update_us = texture_update_us;
        self
    }

    pub fn total_us(&self) -> u64 {
        self.prepaint_us
            .saturating_add(self.offscreen_us)
            .saturating_add(self.paint_us)
    }

    pub fn offscreen_us(&self) -> u64 {
        self.offscreen_us
    }

    pub fn readback_wait_us(&self) -> u64 {
        self.readback_wait_us
    }

    pub fn readback_copy_us(&self) -> u64 {
        self.readback_copy_us
    }

    pub fn texture_update_us(&self) -> u64 {
        self.texture_update_us
    }

    pub fn layout_us(&self) -> u64 {
        self.layout_us
    }

    pub fn prepaint_us(&self) -> u64 {
        self.prepaint_us
    }

    pub fn paint_us(&self) -> u64 {
        self.paint_us
    }

    pub fn nodes(&self) -> usize {
        self.nodes
    }

    pub fn edges(&self) -> usize {
        self.edges
    }

    pub fn visible_nodes(&self) -> usize {
        self.visible_nodes
    }

    pub fn visible_edges(&self) -> usize {
        self.visible_edges
    }

    pub fn measures(&self) -> u32 {
        self.measures
    }

    pub fn hit_tests(&self) -> u32 {
        self.hit_tests
    }

    pub fn hit_us(&self) -> u64 {
        self.hit_us
    }

    pub fn render_us(&self) -> u64 {
        self.render_us
    }

    pub fn render_backend(&self) -> RenderBackend {
        self.render_backend
    }

    pub fn rtree_queries(&self) -> u32 {
        self.rtree_queries
    }

    pub fn rtree_us(&self) -> u64 {
        self.rtree_us
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn gesture(&self) -> Option<GraphGesture> {
        self.gesture
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default)]
pub struct MinimapSample {
    pub(crate) prepaint_us: u64,
    pub(crate) paint_us: u64,
    pub(crate) nodes: usize,
}

impl MinimapSample {
    pub fn new(prepaint_us: u64, paint_us: u64, nodes: usize) -> Self {
        Self {
            prepaint_us,
            paint_us,
            nodes,
        }
    }

    pub fn prepaint_us(&self) -> u64 {
        self.prepaint_us
    }

    pub fn paint_us(&self) -> u64 {
        self.paint_us
    }

    pub fn nodes(&self) -> usize {
        self.nodes
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphPerfCounters {
    pub full_scene_rebuilds: u64,
    pub static_scene_hits: u64,
    pub fallback_recoveries: u64,
}

impl GraphPerfCounters {
    pub fn new(
        full_scene_rebuilds: u64,
        static_scene_hits: u64,
        fallback_recoveries: u64,
    ) -> Self {
        Self {
            full_scene_rebuilds,
            static_scene_hits,
            fallback_recoveries,
        }
    }
}

pub trait GraphPerfSink {
    fn frame(&self, _sample: FrameSample) {}

    fn counters(&self, _counters: GraphPerfCounters) {}

    fn detailed(&self) -> bool {
        false
    }

    fn gesture_started(&self, _gesture: GraphGesture, _zoom: f32, _nodes: usize) {}

    fn gesture_ended(
        &self,
        _gesture: GraphGesture,
        _duration_ms: f64,
        _zoom_start: f32,
        _zoom_end: f32,
        _nodes: usize,
    ) {
    }

    fn minimap(&self, _sample: MinimapSample) {}

    fn pointer_pressed(&self) {}

    fn zoom_input(&self, _gesture: GraphGesture) {}
}

pub(crate) struct PhaseTimer {
    started: Option<Instant>,
}

impl PhaseTimer {
    pub(crate) fn start(enabled: bool) -> Self {
        Self {
            started: enabled.then(Instant::now),
        }
    }

    pub(crate) fn elapsed_us(&mut self) -> u64 {
        self.started
            .take()
            .map(|started| micros(started.elapsed()))
            .unwrap_or(0)
    }
}

pub(crate) fn micros(duration: std::time::Duration) -> u64 {
    duration.as_micros().min(u128::from(u64::MAX)) as u64
}

pub(crate) fn millis(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
