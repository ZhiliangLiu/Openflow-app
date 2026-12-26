use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

use bytemuck::Pod;
use bytemuck::Zeroable;
use gpui_kit::Bounds;
use gpui_kit::DevicePixels;
use gpui_kit::DynamicTexture;
use gpui_kit::GpuSpecs;
use gpui_kit::Hsla;
use gpui_kit::Point as GpuiPoint;
use gpui_kit::RenderImage;
use gpui_kit::Rgba;
use gpui_kit::Size as GpuiSize;
use gpui_kit::Window;
use image::Frame;
use image::RgbaImage;
use tracing::debug;
use tracing::warn;

use crate::perf::PhaseTimer;
use crate::render::ARROW_SPREAD;
use crate::render::MIN_EDGE_STRENGTH;
use crate::render::visible_edge_strength;

const SHADER_SOURCE: &str = include_str!("canvas_shaders.wgsl");
const BACKEND_ENV_VAR: &str = "OPENFLOW_CANVAS_BACKEND";
pub(crate) const MAX_OFFSCREEN_DIMENSION: u32 = 4096;
const READBACK_TIMEOUT: Duration = Duration::from_millis(250);
const READBACK_POLL_INTERVAL: Duration = Duration::from_micros(75);
const READBACK_WARN_INTERVAL: Duration = Duration::from_secs(5);
const MAX_REJECTED_TEXTURE_UPDATES: u32 = 3;
const SOFTWARE_CURVE_TOLERANCE_PX: f32 = 0.25;
const MAX_SOFTWARE_CURVE_SEGMENTS: usize = 32;
pub(crate) const EDGE_ARROW: f32 = 4.0;
pub(crate) const EDGE_JOINS_START: f32 = 8.0;
pub(crate) const EDGE_JOINS_END: f32 = 16.0;
const EDGE_DASHED: f32 = 32.0;
const DASH_LENGTH: f32 = 8.0;
const DASH_PERIOD: f32 = 14.0;
const DASH_STEPS_PER_UNIT: f32 = 256.0;
const MAX_SEGMENT_DASHES: f32 = 4096.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CanvasBackendKind {
    WgpuHardware,
    #[default]
    SoftwareRaster,
    GpuiBatched,
}

pub(crate) fn select_canvas_backend(
    gpu_specs: Option<&GpuSpecs>,
    env_override: Option<&str>,
) -> CanvasBackendKind {
    if let Some(override_value) = env_override {
        if override_value.eq_ignore_ascii_case("fallback")
            || override_value.eq_ignore_ascii_case("gpui")
        {
            return CanvasBackendKind::GpuiBatched;
        }
        if override_value.eq_ignore_ascii_case("software")
            || override_value.eq_ignore_ascii_case("cpu")
        {
            return CanvasBackendKind::SoftwareRaster;
        }
        if override_value.eq_ignore_ascii_case("wgpu")
            || override_value.eq_ignore_ascii_case("hardware")
        {
            return CanvasBackendKind::WgpuHardware;
        }
    }
    if gpu_specs.is_some_and(|specs| specs.is_software_emulated) {
        return CanvasBackendKind::SoftwareRaster;
    }
    CanvasBackendKind::WgpuHardware
}

pub(crate) fn resolve_env_backend_override() -> Option<String> {
    std::env::var(BACKEND_ENV_VAR).ok()
}

pub(crate) fn hsla_to_rgba_array(color: Hsla) -> [f32; 4] {
    let rgba: Rgba = color.into();
    [rgba.r, rgba.g, rgba.b, rgba.a]
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct CanvasUniforms {
    pub(crate) viewport_size: [f32; 2],
    pub(crate) camera_origin: [f32; 2],
    pub(crate) zoom: f32,
    pub(crate) grid_spacing: f32,
    pub(crate) grid_radius: f32,
    pub(crate) show_grid: u32,
    pub(crate) background_color: [f32; 4],
    pub(crate) grid_color: [f32; 4],
    pub(crate) scale_params: [f32; 4],
    pub(crate) edge_dim_params: [f32; 4],
}

impl CanvasUniforms {
    fn same_except_camera_origin(&self, other: &Self) -> bool {
        self.viewport_size[0].to_bits() == other.viewport_size[0].to_bits()
            && self.viewport_size[1].to_bits() == other.viewport_size[1].to_bits()
            && self.zoom.to_bits() == other.zoom.to_bits()
            && self.grid_spacing.to_bits() == other.grid_spacing.to_bits()
            && self.grid_radius.to_bits() == other.grid_radius.to_bits()
            && self.show_grid == other.show_grid
            && f32x4_eq(self.background_color, other.background_color)
            && f32x4_eq(self.grid_color, other.grid_color)
            && f32x4_eq(self.scale_params, other.scale_params)
            && f32x4_eq(self.edge_dim_params, other.edge_dim_params)
    }
}

fn f32x4_eq(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0].to_bits() == b[0].to_bits()
        && a[1].to_bits() == b[1].to_bits()
        && a[2].to_bits() == b[2].to_bits()
        && a[3].to_bits() == b[3].to_bits()
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct EdgeInstance {
    pub(crate) point0: [f32; 2],
    pub(crate) point1: [f32; 2],
    pub(crate) point2: [f32; 2],
    pub(crate) point3: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) width_and_style: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct CardInstance {
    pub(crate) bounds: [f32; 4],
    pub(crate) fill_color: [f32; 4],
    pub(crate) border_color: [f32; 4],
    pub(crate) strip_color: [f32; 4],
    pub(crate) params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct CircleInstance {
    pub(crate) center_and_radius: [f32; 4],
    pub(crate) fill_color: [f32; 4],
    pub(crate) border_color: [f32; 4],
}

pub(crate) struct WgpuCanvasFrameInput<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scene_key: u64,
    pub(crate) uniforms: CanvasUniforms,
    pub(crate) edges: &'a [EdgeInstance],
    pub(crate) cards: &'a [CardInstance],
    pub(crate) circles: &'a [CircleInstance],
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DynamicCanvasOverlay<'a> {
    pub(crate) dynamic_key: u64,
    pub(crate) edges: &'a [EdgeInstance],
    pub(crate) cards: &'a [CardInstance],
    pub(crate) circles: &'a [CircleInstance],
    pub(crate) static_edge_patches: &'a [(usize, EdgeInstance)],
    pub(crate) static_card_patches: &'a [(usize, CardInstance)],
    pub(crate) static_circle_patches: &'a [(usize, CircleInstance)],
}

struct OffscreenTarget {
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HardwareRenderTimings {
    pub(crate) readback_wait_us: u64,
    pub(crate) readback_copy_us: u64,
    pub(crate) texture_update_us: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadbackError {
    TimedOut,
    Failed,
}

fn staging_map_outcome(
    receiver: &mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
) -> Option<Result<(), ReadbackError>> {
    match receiver.try_recv() {
        Ok(Ok(())) => Some(Ok(())),
        Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => Some(Err(ReadbackError::Failed)),
        Err(mpsc::TryRecvError::Empty) => None,
    }
}

fn wait_for_staging_map<PollFailure>(
    receiver: &mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    timeout: Duration,
    mut poll: impl FnMut() -> Result<(), PollFailure>,
) -> Result<(), ReadbackError> {
    if let Some(outcome) = staging_map_outcome(receiver) {
        return outcome;
    }
    let started = Instant::now();
    loop {
        poll().map_err(|_| ReadbackError::Failed)?;
        if let Some(outcome) = staging_map_outcome(receiver) {
            return outcome;
        }
        if started.elapsed() >= timeout {
            return Err(ReadbackError::TimedOut);
        }
        std::thread::sleep(READBACK_POLL_INTERVAL);
    }
}

fn copy_visible_rows(source: &[u8], source_stride: usize, row_bytes: usize, pixels: &mut [u8]) {
    for (source_row, row) in source
        .chunks(source_stride)
        .zip(pixels.chunks_exact_mut(row_bytes))
    {
        if let Some(visible) = source_row.get(..row_bytes) {
            row.copy_from_slice(visible);
        }
    }
}

enum TextureUpload {
    Current(DynamicTexture),
    Stale(DynamicTexture),
}

#[derive(Default)]
struct PersistentTexture {
    current: Option<(DynamicTexture, GpuiSize<DevicePixels>)>,
    rejected_updates: u32,
}

impl PersistentTexture {
    fn upload(
        &mut self,
        window: &mut Window,
        width: u32,
        height: u32,
        pixels: &[u8],
        bytes_per_row: u32,
    ) -> Option<TextureUpload> {
        let size = GpuiSize::new(
            DevicePixels(i32::try_from(width).ok()?),
            DevicePixels(i32::try_from(height).ok()?),
        );
        if let Some((texture, current_size)) = self.current
            && current_size == size
        {
            let full_bounds = Bounds::new(GpuiPoint::default(), size);
            match window.update_dynamic_texture(texture, full_bounds, pixels, bytes_per_row) {
                Ok(()) => {
                    self.rejected_updates = 0;
                    return Some(TextureUpload::Current(texture));
                }
                Err(error) => {
                    self.rejected_updates = self.rejected_updates.saturating_add(1);
                    debug!(
                        ?error,
                        count = self.rejected_updates,
                        "canvas texture update rejected"
                    );
                    if self.rejected_updates < MAX_REJECTED_TEXTURE_UPDATES {
                        return Some(TextureUpload::Stale(texture));
                    }
                }
            }
        }
        if let Some((previous, _)) = self.current.take() {
            window.remove_dynamic_texture(previous);
        }
        self.rejected_updates = 0;
        match window.create_dynamic_texture(size, pixels, bytes_per_row) {
            Ok(texture) => {
                self.current = Some((texture, size));
                Some(TextureUpload::Current(texture))
            }
            Err(error) => {
                debug!(?error, "canvas texture creation unavailable, falling back");
                None
            }
        }
    }
}

impl Drop for PersistentTexture {
    fn drop(&mut self) {
        if let Some((texture, _)) = self.current.take() {
            texture.remove();
        }
    }
}

struct ReusableInstanceBuffer {
    buffer: wgpu::Buffer,
    capacity_bytes: u64,
}

impl ReusableInstanceBuffer {
    fn upload<T: Pod>(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        items: &[T],
    ) -> u64 {
        if items.is_empty() {
            return 0;
        }
        let bytes = bytemuck::cast_slice(items);
        let required = bytes.len() as u64;
        let needs_realloc = slot
            .as_ref()
            .is_none_or(|existing| existing.capacity_bytes < required);
        if needs_realloc {
            let capacity = required.next_power_of_two().max(4096);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *slot = Some(Self {
                buffer,
                capacity_bytes: capacity,
            });
        }
        if let Some(existing) = slot.as_ref() {
            queue.write_buffer(&existing.buffer, 0, bytes);
        }
        required
    }

    fn patch_items<T: Pod>(
        slot: &Option<Self>,
        queue: &wgpu::Queue,
        patches: &[(usize, T)],
        uploaded_bytes: u64,
    ) {
        let Some(existing) = slot.as_ref() else {
            return;
        };
        let stride = std::mem::size_of::<T>() as u64;
        if stride == 0 {
            return;
        }
        for (index, item) in patches {
            let offset = (*index as u64).saturating_mul(stride);
            if offset.saturating_add(stride) <= uploaded_bytes {
                queue.write_buffer(&existing.buffer, offset, bytemuck::bytes_of(item));
            }
        }
    }
}

fn is_hardware_device(device_type: wgpu::DeviceType) -> bool {
    matches!(
        device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    )
}

fn adapter_name_matches(adapter_name: &str, preferred: &str) -> bool {
    let adapter_lower = adapter_name.to_ascii_lowercase();
    let preferred_lower = preferred.trim().to_ascii_lowercase();
    if preferred_lower.is_empty() {
        return false;
    }
    adapter_lower == preferred_lower
        || adapter_lower.contains(&preferred_lower)
        || preferred_lower.contains(&adapter_lower)
}

pub(crate) fn choose_adapter_index(
    adapters: &[(String, wgpu::DeviceType)],
    preferred_device_name: Option<&str>,
    allow_software: bool,
) -> Option<usize> {
    if let Some(preferred) = preferred_device_name
        && let Some(index) = adapters.iter().position(|(name, kind)| {
            (allow_software || is_hardware_device(*kind)) && adapter_name_matches(name, preferred)
        })
    {
        return Some(index);
    }
    if let Some(index) = adapters
        .iter()
        .position(|(_, kind)| *kind == wgpu::DeviceType::DiscreteGpu)
    {
        return Some(index);
    }
    if let Some(index) = adapters
        .iter()
        .position(|(_, kind)| *kind == wgpu::DeviceType::IntegratedGpu)
    {
        return Some(index);
    }
    if allow_software && !adapters.is_empty() {
        return Some(0);
    }
    None
}

enum SharedInitState<T> {
    Uninitialized,
    Initializing,
    Ready(Option<Arc<T>>),
}

pub(crate) enum SharedInitPoll<T> {
    Uninitialized,
    Pending,
    Ready(Option<Arc<T>>),
}

struct SharedContextCell<T> {
    state: Mutex<SharedInitState<T>>,
    ready: Condvar,
}

impl<T> SharedContextCell<T> {
    fn new() -> Self {
        Self {
            state: Mutex::new(SharedInitState::Uninitialized),
            ready: Condvar::new(),
        }
    }

    fn poll(&self) -> SharedInitPoll<T> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &*state {
            SharedInitState::Uninitialized => SharedInitPoll::Uninitialized,
            SharedInitState::Initializing => SharedInitPoll::Pending,
            SharedInitState::Ready(value) => SharedInitPoll::Ready(value.clone()),
        }
    }

    fn get_or_init(&self, init: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            let uninitialized = match &*state {
                SharedInitState::Uninitialized => true,
                SharedInitState::Initializing => false,
                SharedInitState::Ready(value) => return value.clone(),
            };
            if uninitialized {
                break;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *state = SharedInitState::Initializing;
        drop(state);
        let mut guard = SharedInitGuard {
            cell: self,
            completed: false,
        };
        let value = init().map(Arc::new);
        guard.completed = true;
        drop(guard);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *state = SharedInitState::Ready(value.clone());
        self.ready.notify_all();
        value
    }
}

struct SharedInitGuard<'a, T> {
    cell: &'a SharedContextCell<T>,
    completed: bool,
}

impl<T> Drop for SharedInitGuard<'_, T> {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let mut state = self
            .cell
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *state = SharedInitState::Ready(None);
        self.cell.ready.notify_all();
    }
}

pub(crate) struct SharedWgpuContext {
    adapter_name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform_bind_group_layout: wgpu::BindGroupLayout,
    grid_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    card_pipeline: wgpu::RenderPipeline,
    circle_pipeline: wgpu::RenderPipeline,
}

impl SharedWgpuContext {
    fn try_new(preferred_device_name: Option<&str>, allow_software_adapter: bool) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let enumerated = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        let summaries: Vec<(String, wgpu::DeviceType)> = enumerated
            .iter()
            .map(|adapter| {
                let info = adapter.get_info();
                (info.name, info.device_type)
            })
            .collect();
        let adapter =
            match choose_adapter_index(&summaries, preferred_device_name, allow_software_adapter) {
                Some(index) => enumerated.into_iter().nth(index)?,
                None => {
                    let fallback = pollster::block_on(instance.request_adapter(
                        &wgpu::RequestAdapterOptions {
                            power_preference: wgpu::PowerPreference::HighPerformance,
                            compatible_surface: None,
                            force_fallback_adapter: false,
                            apply_limit_buckets: false,
                        },
                    ))
                    .ok()?;
                    let info = fallback.get_info();
                    if !allow_software_adapter && !is_hardware_device(info.device_type) {
                        debug!(
                            adapter = info.name.as_str(),
                            device_type = ?info.device_type,
                            "skipping non-hardware wgpu adapter for canvas"
                        );
                        return None;
                    }
                    fallback
                }
            };
        let info = adapter.get_info();
        let adapter_limits = adapter.limits();
        if adapter_limits.max_texture_dimension_2d < MAX_OFFSCREEN_DIMENSION {
            debug!(
                adapter = info.name.as_str(),
                max_texture_dimension_2d = adapter_limits.max_texture_dimension_2d,
                "wgpu adapter cannot fit the offscreen canvas"
            );
            return None;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("openflow-canvas-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter_limits),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            default_queue: wgpu::QueueDescriptor::default(),
        }))
        .ok()?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("openflow-canvas-shaders"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("openflow-canvas-uniform-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("openflow-canvas-pipeline-layout"),
            bind_group_layouts: &[Some(&uniform_bind_group_layout)],
            immediate_size: 0,
        });

        let format = wgpu::TextureFormat::Bgra8Unorm;
        let grid_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "vs_grid",
            "fs_grid",
            &[],
            format,
            None,
        );

        let premul_blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);

        let edge_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<EdgeInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        };
        let edge_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "vs_edge",
            "fs_edge",
            &[Some(edge_layout)],
            format,
            premul_blend,
        );

        let card_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CardInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let card_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "vs_card",
            "fs_card",
            &[Some(card_layout)],
            format,
            premul_blend,
        );

        let circle_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CircleInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let circle_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "vs_circle",
            "fs_circle",
            &[Some(circle_layout)],
            format,
            premul_blend,
        );

        Some(Self {
            adapter_name: info.name.clone(),
            device,
            queue,
            uniform_bind_group_layout,
            grid_pipeline,
            edge_pipeline,
            card_pipeline,
            circle_pipeline,
        })
    }
}

static HARDWARE_CONTEXT: OnceLock<SharedContextCell<SharedWgpuContext>> = OnceLock::new();

fn hardware_context_cell() -> &'static SharedContextCell<SharedWgpuContext> {
    HARDWARE_CONTEXT.get_or_init(|| SharedContextCell::new())
}

pub(crate) struct WgpuCanvasRenderer {
    shared: Arc<SharedWgpuContext>,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    edge_buffer: Option<ReusableInstanceBuffer>,
    card_buffer: Option<ReusableInstanceBuffer>,
    circle_buffer: Option<ReusableInstanceBuffer>,
    dynamic_edge_buffer: Option<ReusableInstanceBuffer>,
    dynamic_card_buffer: Option<ReusableInstanceBuffer>,
    dynamic_circle_buffer: Option<ReusableInstanceBuffer>,
    uploaded_scene_key: Option<u64>,
    uploaded_dynamic_key: Option<u64>,
    uploaded_edge_bytes: u64,
    uploaded_edge_count: u32,
    uploaded_card_bytes: u64,
    uploaded_card_count: u32,
    uploaded_circle_bytes: u64,
    uploaded_circle_count: u32,
    uploaded_dynamic_edge_bytes: u64,
    uploaded_dynamic_edge_count: u32,
    uploaded_dynamic_card_bytes: u64,
    uploaded_dynamic_card_count: u32,
    uploaded_dynamic_circle_bytes: u64,
    uploaded_dynamic_circle_count: u32,
    upload_count: u64,
    target: Option<OffscreenTarget>,
    pixels: Vec<u8>,
    texture: PersistentTexture,
    needs_texture_retry: bool,
    last_readback_warning: Option<Instant>,
}

impl WgpuCanvasRenderer {
    pub(crate) fn poll_cached_hardware() -> SharedInitPoll<SharedWgpuContext> {
        hardware_context_cell().poll()
    }

    pub(crate) fn warm_hardware_cache(preferred_device_name: Option<&str>) {
        if hardware_context_cell()
            .get_or_init(|| SharedWgpuContext::try_new(preferred_device_name, false))
            .is_none()
        {
            debug!("canvas hardware context unavailable");
        }
    }

    pub(crate) fn adapter_name(&self) -> &str {
        self.shared.adapter_name.as_str()
    }

    #[cfg(test)]
    fn try_new(preferred_device_name: Option<&str>, allow_software_adapter: bool) -> Option<Self> {
        let shared = SharedWgpuContext::try_new(preferred_device_name, allow_software_adapter)?;
        Some(Self::from_shared(Arc::new(shared)))
    }

    pub(crate) fn from_shared(shared: Arc<SharedWgpuContext>) -> Self {
        let uniform_buffer = shared.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("openflow-canvas-uniforms"),
            size: std::mem::size_of::<CanvasUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("openflow-canvas-uniform-bind-group"),
            layout: &shared.uniform_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        Self {
            shared,
            uniform_buffer,
            uniform_bind_group,
            edge_buffer: None,
            card_buffer: None,
            circle_buffer: None,
            dynamic_edge_buffer: None,
            dynamic_card_buffer: None,
            dynamic_circle_buffer: None,
            uploaded_scene_key: None,
            uploaded_dynamic_key: None,
            uploaded_edge_bytes: 0,
            uploaded_edge_count: 0,
            uploaded_card_bytes: 0,
            uploaded_card_count: 0,
            uploaded_circle_bytes: 0,
            uploaded_circle_count: 0,
            uploaded_dynamic_edge_bytes: 0,
            uploaded_dynamic_edge_count: 0,
            uploaded_dynamic_card_bytes: 0,
            uploaded_dynamic_card_count: 0,
            uploaded_dynamic_circle_bytes: 0,
            uploaded_dynamic_circle_count: 0,
            upload_count: 0,
            target: None,
            pixels: Vec::new(),
            texture: PersistentTexture::default(),
            needs_texture_retry: false,
            last_readback_warning: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn render(&mut self, input: &WgpuCanvasFrameInput<'_>) -> Option<Arc<RenderImage>> {
        self.render_with_overlay(input, &DynamicCanvasOverlay::default())
    }

    #[cfg(test)]
    pub(crate) fn render_with_overlay(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
    ) -> Option<Arc<RenderImage>> {
        let mapped = self.read_back_frame(input, overlay, &mut HardwareRenderTimings::default())?;
        let target = self.target.as_ref()?;
        let row_bytes = target.width as usize * 4;
        let mut pixels = vec![0; row_bytes * target.height as usize];
        copy_visible_rows(
            &mapped,
            target.padded_bytes_per_row as usize,
            row_bytes,
            &mut pixels,
        );
        drop(mapped);
        target.staging.unmap();
        let image_buffer = RgbaImage::from_raw(target.width, target.height, pixels)?;
        let frame = Frame::new(image_buffer);
        Some(Arc::new(RenderImage::new(vec![frame])))
    }

    pub(crate) fn needs_texture_retry(&self) -> bool {
        self.needs_texture_retry
    }

    pub(crate) fn render_to_dynamic_texture(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
        window: &mut Window,
    ) -> Result<(DynamicTexture, HardwareRenderTimings), HardwareRenderTimings> {
        self.needs_texture_retry = false;
        let mut timings = HardwareRenderTimings::default();
        let Some(mapped) = self.read_back_frame(input, overlay, &mut timings) else {
            return Err(timings);
        };
        let upload = self.upload_frame(&mapped, window, &mut timings);
        drop(mapped);
        if let Some(target) = &self.target {
            target.staging.unmap();
        }
        match upload {
            Some(TextureUpload::Current(texture)) => Ok((texture, timings)),
            Some(TextureUpload::Stale(texture)) => {
                self.needs_texture_retry = true;
                Ok((texture, timings))
            }
            None => Err(timings),
        }
    }

    fn upload_frame(
        &mut self,
        mapped: &[u8],
        window: &mut Window,
        timings: &mut HardwareRenderTimings,
    ) -> Option<TextureUpload> {
        let target = self.target.as_ref()?;
        let bytes_per_row = target.width * 4;
        let mut copy_timer = PhaseTimer::start(true);
        let pixels = if target.padded_bytes_per_row == bytes_per_row {
            mapped
        } else {
            let row_bytes = bytes_per_row as usize;
            self.pixels.resize(row_bytes * target.height as usize, 0);
            copy_visible_rows(
                mapped,
                target.padded_bytes_per_row as usize,
                row_bytes,
                &mut self.pixels,
            );
            self.pixels.as_slice()
        };
        timings.readback_copy_us = copy_timer.elapsed_us();
        let mut update_timer = PhaseTimer::start(true);
        let upload =
            self.texture
                .upload(window, target.width, target.height, pixels, bytes_per_row);
        timings.texture_update_us = update_timer.elapsed_us();
        upload
    }

    fn read_back_frame(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
        timings: &mut HardwareRenderTimings,
    ) -> Option<wgpu::BufferView> {
        self.submit_frame(input, overlay)?;
        let mut wait_timer = PhaseTimer::start(true);
        let mapped = self.map_staging();
        timings.readback_wait_us = wait_timer.elapsed_us();
        match mapped {
            Ok(mapped) => Some(mapped),
            Err(error) => {
                self.discard_target(error);
                None
            }
        }
    }

    fn map_staging(&self) -> Result<wgpu::BufferView, ReadbackError> {
        let target = self.target.as_ref().ok_or(ReadbackError::Failed)?;
        let slice = target.staging.slice(..);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            if let Err(error) = sender.send(result) {
                debug!(?error, "canvas staging receiver dropped");
            }
        });
        wait_for_staging_map(&receiver, READBACK_TIMEOUT, || {
            self.shared
                .device
                .poll(wgpu::PollType::Poll)
                .map(|_status| ())
        })?;
        slice
            .get_mapped_range()
            .map_err(|_error| ReadbackError::Failed)
    }

    fn discard_target(&mut self, error: ReadbackError) {
        if let Some(target) = self.target.take() {
            target.staging.unmap();
        }
        let now = Instant::now();
        if self.last_readback_warning.is_some_and(|last| {
            now.saturating_duration_since(last) < READBACK_WARN_INTERVAL
        }) {
            return;
        }
        self.last_readback_warning = Some(now);
        match error {
            ReadbackError::TimedOut => {
                warn!("canvas hardware readback timed out, falling back");
            }
            ReadbackError::Failed => warn!("canvas hardware readback failed, falling back"),
        }
    }

    fn submit_frame(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
    ) -> Option<()> {
        let width = input.width.clamp(1, MAX_OFFSCREEN_DIMENSION);
        let height = input.height.clamp(1, MAX_OFFSCREEN_DIMENSION);
        self.ensure_target(width, height);
        let target = self.target.as_ref()?;

        self.shared.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&input.uniforms));

        if self.uploaded_scene_key != Some(input.scene_key) {
            self.uploaded_edge_bytes = ReusableInstanceBuffer::upload(
                &mut self.edge_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-edges",
                input.edges,
            );
            self.uploaded_edge_count = input.edges.len() as u32;
            self.uploaded_card_bytes = ReusableInstanceBuffer::upload(
                &mut self.card_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-cards",
                input.cards,
            );
            self.uploaded_card_count = input.cards.len() as u32;
            self.uploaded_circle_bytes = ReusableInstanceBuffer::upload(
                &mut self.circle_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-circles",
                input.circles,
            );
            self.uploaded_circle_count = input.circles.len() as u32;
            self.uploaded_scene_key = Some(input.scene_key);
            self.uploaded_dynamic_key = None;
            self.upload_count = self.upload_count.wrapping_add(1);
        } else {
            ReusableInstanceBuffer::patch_items(
                &self.edge_buffer,
                &self.shared.queue,
                overlay.static_edge_patches,
                self.uploaded_edge_bytes,
            );
            ReusableInstanceBuffer::patch_items(
                &self.card_buffer,
                &self.shared.queue,
                overlay.static_card_patches,
                self.uploaded_card_bytes,
            );
            ReusableInstanceBuffer::patch_items(
                &self.circle_buffer,
                &self.shared.queue,
                overlay.static_circle_patches,
                self.uploaded_circle_bytes,
            );
        }

        if self.uploaded_dynamic_key != Some(overlay.dynamic_key) {
            self.uploaded_dynamic_edge_bytes = ReusableInstanceBuffer::upload(
                &mut self.dynamic_edge_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-dynamic-edges",
                overlay.edges,
            );
            self.uploaded_dynamic_edge_count = overlay.edges.len() as u32;
            self.uploaded_dynamic_card_bytes = ReusableInstanceBuffer::upload(
                &mut self.dynamic_card_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-dynamic-cards",
                overlay.cards,
            );
            self.uploaded_dynamic_card_count = overlay.cards.len() as u32;
            self.uploaded_dynamic_circle_bytes = ReusableInstanceBuffer::upload(
                &mut self.dynamic_circle_buffer,
                &self.shared.device,
                &self.shared.queue,
                "openflow-canvas-dynamic-circles",
                overlay.circles,
            );
            self.uploaded_dynamic_circle_count = overlay.circles.len() as u32;
            self.uploaded_dynamic_key = Some(overlay.dynamic_key);
        }

        let mut encoder = self
            .shared
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("openflow-canvas-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("openflow-canvas-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_pipeline(&self.shared.grid_pipeline);
            pass.draw(0..3, 0..1);

            if self.uploaded_edge_bytes > 0
                && let Some(slot) = &self.edge_buffer
            {
                pass.set_pipeline(&self.shared.edge_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_edge_bytes));
                pass.draw(0..6, 0..self.uploaded_edge_count);
            }
            if self.uploaded_dynamic_edge_bytes > 0
                && let Some(slot) = &self.dynamic_edge_buffer
            {
                pass.set_pipeline(&self.shared.edge_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_dynamic_edge_bytes));
                pass.draw(0..6, 0..self.uploaded_dynamic_edge_count);
            }
            if self.uploaded_card_bytes > 0
                && let Some(slot) = &self.card_buffer
            {
                pass.set_pipeline(&self.shared.card_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_card_bytes));
                pass.draw(0..6, 0..self.uploaded_card_count);
            }
            if self.uploaded_circle_bytes > 0
                && let Some(slot) = &self.circle_buffer
            {
                pass.set_pipeline(&self.shared.circle_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_circle_bytes));
                pass.draw(0..6, 0..self.uploaded_circle_count);
            }
            if self.uploaded_dynamic_card_bytes > 0
                && let Some(slot) = &self.dynamic_card_buffer
            {
                pass.set_pipeline(&self.shared.card_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_dynamic_card_bytes));
                pass.draw(0..6, 0..self.uploaded_dynamic_card_count);
            }
            if self.uploaded_dynamic_circle_bytes > 0
                && let Some(slot) = &self.dynamic_circle_buffer
            {
                pass.set_pipeline(&self.shared.circle_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..self.uploaded_dynamic_circle_bytes));
                pass.draw(0..6, 0..self.uploaded_dynamic_circle_count);
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_bytes_per_row),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );

        self.shared.queue.submit(std::iter::once(encoder.finish()));
        Some(())
    }

    fn ensure_target(&mut self, width: u32, height: u32) {
        if self
            .target
            .as_ref()
            .is_some_and(|existing| existing.width == width && existing.height == height)
        {
            return;
        }
        let unpadded = width * 4;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded.div_ceil(alignment) * alignment;
        let texture = self.shared.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("openflow-canvas-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let staging = self.shared.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("openflow-canvas-staging"),
            size: u64::from(padded_bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.target = Some(OffscreenTarget {
            width,
            height,
            padded_bytes_per_row,
            texture,
            view,
            staging,
        });
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "wgpu pipeline builder groups shader entry points, vertex layout, format, and blend state"
)]
fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vertex_entry: &str,
    fragment_entry: &str,
    vertex_buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment_entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: vertex_buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipRect {
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
}

impl ClipRect {
    fn is_empty(self) -> bool {
        self.min_x >= self.max_x || self.min_y >= self.max_y
    }
}

#[derive(Default)]
pub(crate) struct SoftwareCanvasRenderer {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    last_scene_key: Option<u64>,
    last_dynamic_key: Option<u64>,
    last_uniforms: Option<CanvasUniforms>,
    dynamic_texture: Option<DynamicTexture>,
    dynamic_texture_size: Option<(u32, u32)>,
    texture_update_us: u64,
    scroll_blit_count: u64,
    full_redraw_count: u64,
}

impl SoftwareCanvasRenderer {
    #[cfg(test)]
    pub(crate) fn render(&mut self, input: &WgpuCanvasFrameInput<'_>) -> Option<Arc<RenderImage>> {
        self.render_with_overlay(input, &DynamicCanvasOverlay::default())
    }

    #[cfg(test)]
    pub(crate) fn render_with_overlay(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
    ) -> Option<Arc<RenderImage>> {
        self.rasterize_frame_with_overlay(input, overlay)?;
        let image_buffer = RgbaImage::from_raw(input.width, input.height, self.pixels.clone())?;
        let frame = Frame::new(image_buffer);
        Some(Arc::new(RenderImage::new(vec![frame])))
    }

    pub(crate) fn render_to_dynamic_texture(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
        window: &mut Window,
    ) -> Result<DynamicTexture, ()> {
        self.texture_update_us = 0;
        let changed = self
            .rasterize_frame_with_overlay(input, overlay)
            .ok_or(())?;
        let bytes_per_row = input.width.checked_mul(4).ok_or(())?;
        let texture_width = i32::try_from(input.width).map_err(|_| ())?;
        let texture_height = i32::try_from(input.height).map_err(|_| ())?;
        let texture_size = GpuiSize::new(DevicePixels(texture_width), DevicePixels(texture_height));
        if !changed
            && let Some(texture) = self.dynamic_texture
            && self.dynamic_texture_size == Some((input.width, input.height))
        {
            return Ok(texture);
        }
        let mut update_timer = PhaseTimer::start(true);
        let uploaded = self.upload_pixels(texture_size, bytes_per_row, window);
        self.texture_update_us = update_timer.elapsed_us();
        uploaded
    }

    pub(crate) fn texture_update_us(&self) -> u64 {
        self.texture_update_us
    }

    fn upload_pixels(
        &mut self,
        texture_size: GpuiSize<DevicePixels>,
        bytes_per_row: u32,
        window: &mut Window,
    ) -> Result<DynamicTexture, ()> {
        let pixel_size = (self.width, self.height);
        if let Some(texture) = self.dynamic_texture
            && self.dynamic_texture_size == Some(pixel_size)
        {
            let full_bounds = Bounds::new(GpuiPoint::default(), texture_size);
            if window
                .update_dynamic_texture(texture, full_bounds, &self.pixels, bytes_per_row)
                .is_ok()
            {
                return Ok(texture);
            }
            window.remove_dynamic_texture(texture);
            self.dynamic_texture = None;
            self.dynamic_texture_size = None;
        } else if let Some(previous) = self.dynamic_texture.take() {
            window.remove_dynamic_texture(previous);
            self.dynamic_texture_size = None;
        }

        match window.create_dynamic_texture(texture_size, &self.pixels, bytes_per_row) {
            Ok(texture) => {
                self.dynamic_texture = Some(texture);
                self.dynamic_texture_size = Some(pixel_size);
                Ok(texture)
            }
            Err(error) => {
                debug!(?error, "dynamic texture creation unavailable, falling back");
                Err(())
            }
        }
    }

    pub(crate) fn release_dynamic_texture(&mut self, window: &mut Window) {
        if let Some(texture) = self.dynamic_texture.take() {
            window.remove_dynamic_texture(texture);
        }
        self.dynamic_texture_size = None;
    }

    pub(crate) fn current_image(&self) -> Option<Arc<RenderImage>> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let image_buffer = RgbaImage::from_raw(self.width, self.height, self.pixels.clone())?;
        let frame = Frame::new(image_buffer);
        Some(Arc::new(RenderImage::new(vec![frame])))
    }

    fn rasterize_frame_with_overlay(
        &mut self,
        input: &WgpuCanvasFrameInput<'_>,
        overlay: &DynamicCanvasOverlay<'_>,
    ) -> Option<bool> {
        if input.width == 0 || input.height == 0 {
            return None;
        }
        let width = input.width as usize;
        let height = input.height as usize;
        let pixel_count = width.checked_mul(height)?;
        let byte_count = pixel_count.checked_mul(4)?;

        let scroll_delta = self.detect_integer_pan(input, overlay.dynamic_key);
        let pixels_changed = match scroll_delta {
            Some((0, 0)) => false,
            Some((dx, dy)) => {
                let mut shifted_uniforms = self.last_uniforms.unwrap_or(input.uniforms);
                shifted_uniforms.camera_origin[0] += dx as f32;
                shifted_uniforms.camera_origin[1] += dy as f32;
                let shifted_input = WgpuCanvasFrameInput {
                    uniforms: shifted_uniforms,
                    ..*input
                };
                shift_pixels_in_place(&mut self.pixels, width, height, dx, dy);
                let dirty_rects = compute_dirty_strips(width as i32, height as i32, dx, dy);
                for clip in dirty_rects.into_iter().flatten() {
                    if !clip.is_empty() {
                        render_software_region(
                            &mut self.pixels,
                            width,
                            height,
                            clip,
                            &shifted_input,
                            overlay,
                        );
                    }
                }
                self.last_uniforms = Some(shifted_uniforms);
                self.scroll_blit_count = self.scroll_blit_count.wrapping_add(1);
                true
            }
            None => {
                if self.pixels.len() != byte_count {
                    self.pixels.resize(byte_count, 0);
                }
                let full_clip = ClipRect {
                    min_x: 0,
                    min_y: 0,
                    max_x: width as i32,
                    max_y: height as i32,
                };
                render_software_region(&mut self.pixels, width, height, full_clip, input, overlay);
                self.last_uniforms = Some(input.uniforms);
                self.full_redraw_count = self.full_redraw_count.wrapping_add(1);
                true
            }
        };

        self.width = input.width;
        self.height = input.height;
        self.last_scene_key = Some(input.scene_key);
        self.last_dynamic_key = Some(overlay.dynamic_key);
        Some(pixels_changed)
    }

    fn detect_integer_pan(
        &self,
        input: &WgpuCanvasFrameInput<'_>,
        dynamic_key: u64,
    ) -> Option<(i32, i32)> {
        if self.width != input.width || self.height != input.height {
            return None;
        }
        if self.last_scene_key != Some(input.scene_key)
            || self.last_dynamic_key != Some(dynamic_key)
        {
            return None;
        }
        let previous = self.last_uniforms?;
        if !previous.same_except_camera_origin(&input.uniforms) {
            return None;
        }
        let dx_f = input.uniforms.camera_origin[0] - previous.camera_origin[0];
        let dy_f = input.uniforms.camera_origin[1] - previous.camera_origin[1];
        if !dx_f.is_finite() || !dy_f.is_finite() {
            return None;
        }
        let dx_round = dx_f.round();
        let dy_round = dy_f.round();
        if (dx_f - dx_round).abs() > 1e-3 || (dy_f - dy_round).abs() > 1e-3 {
            return None;
        }
        if dx_round.abs() >= input.width as f32 || dy_round.abs() >= input.height as f32 {
            return None;
        }
        let dx = dx_round as i32;
        let dy = dy_round as i32;
        if dx.unsigned_abs() >= input.width || dy.unsigned_abs() >= input.height {
            return None;
        }
        Some((dx, dy))
    }
}

impl Drop for SoftwareCanvasRenderer {
    fn drop(&mut self) {
        if let Some(texture) = self.dynamic_texture.take() {
            texture.remove();
        }
    }
}

fn shift_pixels_in_place(pixels: &mut [u8], width: usize, height: usize, dx: i32, dy: i32) {
    let row_stride = width * 4;
    let abs_dx = dx.unsigned_abs() as usize;
    let abs_dy = dy.unsigned_abs() as usize;
    if abs_dx >= width || abs_dy >= height {
        return;
    }
    let copy_cols = width - abs_dx;
    let copy_bytes = copy_cols * 4;
    let src_x_bytes = if dx < 0 { abs_dx * 4 } else { 0 };
    let dst_x_bytes = if dx > 0 { abs_dx * 4 } else { 0 };
    let copy_rows = height - abs_dy;

    if dy > 0 {
        for offset in (0..copy_rows).rev() {
            let src_row = offset;
            let dst_row = offset + abs_dy;
            let src_start = src_row * row_stride + src_x_bytes;
            let dst_start = dst_row * row_stride + dst_x_bytes;
            pixels.copy_within(src_start..src_start + copy_bytes, dst_start);
        }
    } else {
        for offset in 0..copy_rows {
            let src_row = offset + abs_dy;
            let dst_row = offset;
            let src_start = src_row * row_stride + src_x_bytes;
            let dst_start = dst_row * row_stride + dst_x_bytes;
            pixels.copy_within(src_start..src_start + copy_bytes, dst_start);
        }
    }
}

fn compute_dirty_strips(width: i32, height: i32, dx: i32, dy: i32) -> [Option<ClipRect>; 2] {
    let horiz = if dy > 0 {
        Some(ClipRect {
            min_x: 0,
            min_y: 0,
            max_x: width,
            max_y: dy.min(height),
        })
    } else if dy < 0 {
        Some(ClipRect {
            min_x: 0,
            min_y: (height + dy).max(0),
            max_x: width,
            max_y: height,
        })
    } else {
        None
    };

    let v_min_y = if dy > 0 { dy.min(height) } else { 0 };
    let v_max_y = if dy < 0 { (height + dy).max(0) } else { height };
    let vert = if dx > 0 {
        Some(ClipRect {
            min_x: 0,
            min_y: v_min_y,
            max_x: dx.min(width),
            max_y: v_max_y,
        })
    } else if dx < 0 {
        Some(ClipRect {
            min_x: (width + dx).max(0),
            min_y: v_min_y,
            max_x: width,
            max_y: v_max_y,
        })
    } else {
        None
    };

    [horiz, vert]
}

fn render_software_region(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    input: &WgpuCanvasFrameInput<'_>,
    overlay: &DynamicCanvasOverlay<'_>,
) {
    let bg = rgba_f32_to_bgra_u8(input.uniforms.background_color);
    fill_rect_bg(pixels, width, clip, bg);

    if input.uniforms.show_grid != 0 && input.uniforms.grid_spacing > 0.0 {
        draw_software_grid(pixels, width, height, clip, &input.uniforms);
    }
    let mut last_stamp = EMPTY_STAMP;
    for edge in input.edges.iter().chain(overlay.edges) {
        if edge_misses(edge, clip, &input.uniforms) {
            last_stamp = EMPTY_STAMP;
            continue;
        }
        last_stamp = draw_software_edge(
            pixels,
            width,
            height,
            clip,
            edge,
            &input.uniforms,
            last_stamp,
        );
        draw_software_arrowhead(pixels, width, height, clip, edge, &input.uniforms);
    }
    for card in input.cards {
        draw_software_card(pixels, width, height, clip, card, &input.uniforms);
    }
    for circle in input.circles {
        draw_software_circle(pixels, width, height, clip, circle, &input.uniforms);
    }
    for card in overlay.cards {
        draw_software_card(pixels, width, height, clip, card, &input.uniforms);
    }
    for circle in overlay.circles {
        draw_software_circle(pixels, width, height, clip, circle, &input.uniforms);
    }
}

fn fill_rect_bg(pixels: &mut [u8], width: usize, clip: ClipRect, bg: [u8; 4]) {
    let x_start = clip.min_x.max(0) as usize;
    let x_end = clip.max_x.max(0) as usize;
    let y_start = clip.min_y.max(0) as usize;
    let y_end = clip.max_y.max(0) as usize;
    for py in y_start..y_end {
        let row_offset = py * width;
        let start = (row_offset + x_start) * 4;
        let end = (row_offset + x_end) * 4;
        if let Some(slice) = pixels.get_mut(start..end) {
            for chunk in slice.as_chunks_mut::<4>().0 {
                chunk.copy_from_slice(&bg);
            }
        }
    }
}

#[cfg(test)]
fn render_software_canvas(input: &WgpuCanvasFrameInput<'_>) -> Option<Arc<RenderImage>> {
    SoftwareCanvasRenderer::default().render(input)
}

fn world_to_screen_px(point: [f32; 2], uniforms: &CanvasUniforms) -> [f32; 2] {
    [
        point[0] * uniforms.zoom + uniforms.camera_origin[0],
        point[1] * uniforms.zoom + uniforms.camera_origin[1],
    ]
}

fn rgba_f32_to_bgra_u8(color: [f32; 4]) -> [u8; 4] {
    let red = (color[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let green = (color[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let blue = (color[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let alpha = (color[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    [blue, green, red, alpha]
}

#[expect(
    clippy::too_many_arguments,
    reason = "pixel blender receives framebuffer slice, dimensions, clip rect, coordinates, color, and coverage"
)]
fn blend_pixel_clipped(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    x: i32,
    y: i32,
    color: [u8; 4],
    coverage: f32,
) {
    if x < clip.min_x
        || y < clip.min_y
        || x >= clip.max_x
        || y >= clip.max_y
        || x < 0
        || y < 0
        || x as usize >= width
        || y as usize >= height
    {
        return;
    }
    let alpha = ((f32::from(color[3]) / 255.0) * coverage).clamp(0.0, 1.0);
    if alpha <= 0.001 {
        return;
    }
    let index = (y as usize * width + x as usize) * 4;
    let Some(dst) = pixels.get_mut(index..index + 4) else {
        return;
    };
    if alpha >= 0.999 {
        dst[0] = color[0];
        dst[1] = color[1];
        dst[2] = color[2];
        dst[3] = 255;
        return;
    }
    let inv = 1.0 - alpha;
    dst[0] = (f32::from(color[0]) * alpha + f32::from(dst[0]) * inv + 0.5) as u8;
    dst[1] = (f32::from(color[1]) * alpha + f32::from(dst[1]) * inv + 0.5) as u8;
    dst[2] = (f32::from(color[2]) * alpha + f32::from(dst[2]) * inv + 0.5) as u8;
    dst[3] = (255.0 * alpha + f32::from(dst[3]) * inv + 0.5) as u8;
}

fn composite_over_bgra(top: [u8; 4], bottom: [u8; 4]) -> [u8; 4] {
    if top[3] == 255 || bottom[3] == 0 {
        return top;
    }
    if top[3] == 0 {
        return bottom;
    }
    let ta = f32::from(top[3]) / 255.0;
    let ba = f32::from(bottom[3]) / 255.0;
    let inv_ta = 1.0 - ta;
    let out_a = ta + ba * inv_ta;
    if out_a <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let out_b = (f32::from(top[0]) * ta + f32::from(bottom[0]) * ba * inv_ta) / out_a;
    let out_g = (f32::from(top[1]) * ta + f32::from(bottom[1]) * ba * inv_ta) / out_a;
    let out_r = (f32::from(top[2]) * ta + f32::from(bottom[2]) * ba * inv_ta) / out_a;
    [
        out_b.clamp(0.0, 255.0).round() as u8,
        out_g.clamp(0.0, 255.0).round() as u8,
        out_r.clamp(0.0, 255.0).round() as u8,
        (out_a * 255.0).clamp(0.0, 255.0).round() as u8,
    ]
}

fn draw_software_grid(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    uniforms: &CanvasUniforms,
) {
    let step = uniforms.grid_spacing * uniforms.zoom;
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    let color = rgba_f32_to_bgra_u8(uniforms.grid_color);
    let radius = uniforms.grid_radius.max(0.75);
    let bound = radius.ceil() as i32;
    let pad = bound as f32 + 1.0;

    let min_x_f = clip.min_x as f32 - pad;
    let max_x_f = clip.max_x as f32 + pad;
    let min_y_f = clip.min_y as f32 - pad;
    let max_y_f = clip.max_y as f32 + pad;

    let first_col = ((min_x_f - uniforms.camera_origin[0]) / step).floor() as i64;
    let last_col = ((max_x_f - uniforms.camera_origin[0]) / step).ceil() as i64;
    let first_row = ((min_y_f - uniforms.camera_origin[1]) / step).floor() as i64;
    let last_row = ((max_y_f - uniforms.camera_origin[1]) / step).ceil() as i64;

    for row in first_row..=last_row {
        let y = uniforms.camera_origin[1] + row as f32 * step;
        if y < min_y_f || y > max_y_f {
            continue;
        }
        let cy = y.round() as i32;
        for col in first_col..=last_col {
            let x = uniforms.camera_origin[0] + col as f32 * step;
            if x < min_x_f || x > max_x_f {
                continue;
            }
            let cx = x.round() as i32;
            for dy in -bound..=bound {
                for dx in -bound..=bound {
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
                    if coverage > 0.0 {
                        blend_pixel_clipped(
                            pixels,
                            width,
                            height,
                            clip,
                            cx + dx,
                            cy + dy,
                            color,
                            coverage,
                        );
                    }
                }
            }
        }
    }
}

const STAMP_PIXELS: usize = 3;

type StrokeStamp = [(i32, i32, f32); STAMP_PIXELS * 2];

const EMPTY_STAMP: StrokeStamp = [(0, 0, 0.0); STAMP_PIXELS * 2];

fn stroke_pixels(position: f32, is_thick: bool) -> [(i32, f32); STAMP_PIXELS] {
    let pixel = position.floor();
    let offset = position - pixel;
    let pixel = pixel as i32;
    if !is_thick {
        return [(pixel, 1.0 - offset), (pixel + 1, offset), (pixel - 1, 0.0)];
    }
    let outer = if offset < 0.5 {
        (pixel - 1, 0.5 - offset)
    } else {
        (pixel + 2, offset - 0.5)
    };
    [
        (pixel, (1.5 - offset).min(1.0)),
        (pixel + 1, (0.5 + offset).min(1.0)),
        outer,
    ]
}

fn resting_edge_rgba(color: [f32; 4], uniforms: &CanvasUniforms) -> [f32; 4] {
    let [focus_dim, weak_fade, ..] = uniforms.edge_dim_params;
    let strength = visible_edge_strength(color[3], focus_dim, weak_fade);
    if strength < MIN_EDGE_STRENGTH {
        return [0.0; 4];
    }
    let [red, green, blue, _] = uniforms.background_color;
    let mix = |from: f32, to: f32| from + (to - from) * strength;
    [
        mix(red, color[0]),
        mix(green, color[1]),
        mix(blue, color[2]),
        1.0,
    ]
}

fn edge_extent(edge: &EdgeInstance) -> f32 {
    let spread = |axis: usize| {
        let values = [
            edge.point0[axis],
            edge.point1[axis],
            edge.point2[axis],
            edge.point3[axis],
        ];
        let smallest = values.into_iter().fold(f32::INFINITY, f32::min);
        let largest = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
        largest - smallest
    };
    spread(0).max(spread(1))
}

fn edge_misses(edge: &EdgeInstance, clip: ClipRect, uniforms: &CanvasUniforms) -> bool {
    let stroke_width = (edge.width_and_style[0] * uniforms.scale_params[0]).max(1.0);
    let margin = stroke_width + uniforms.edge_dim_params[2] + 1.0;
    let misses = |axis: usize, start: i32, end: i32| {
        let before = start as f32 - margin;
        let after = end as f32 + margin;
        let place = |point: [f32; 2]| point[axis] * uniforms.zoom + uniforms.camera_origin[axis];
        let points = [edge.point0, edge.point1, edge.point2, edge.point3];
        points.iter().all(|point| place(*point) < before)
            || points.iter().all(|point| place(*point) >= after)
    };
    misses(0, clip.min_x, clip.max_x) || misses(1, clip.min_y, clip.max_y)
}

fn draw_software_edge(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    edge: &EdgeInstance,
    uniforms: &CanvasUniforms,
    previous_stamp: StrokeStamp,
) -> StrokeStamp {
    let dash_start = edge_dash_start(edge.width_and_style[1]);
    let packed_style = edge.width_and_style[1] % EDGE_DASHED;
    let joins_end = packed_style >= EDGE_JOINS_END - 0.5;
    let start_and_style = if joins_end {
        packed_style - EDGE_JOINS_END
    } else {
        packed_style
    };
    let joins_start = start_and_style >= EDGE_JOINS_START - 0.5;
    let arrow_and_style = if joins_start {
        start_and_style - EDGE_JOINS_START
    } else {
        start_and_style
    };
    let raw_style = if arrow_and_style >= EDGE_ARROW - 0.5 {
        arrow_and_style - EDGE_ARROW
    } else {
        arrow_and_style
    };
    let mut stamp = if joins_start {
        previous_stamp
    } else {
        EMPTY_STAMP
    };
    let is_dynamic = raw_style >= 1.5;
    let style = if is_dynamic {
        raw_style - 2.0
    } else {
        raw_style
    };
    let effective_rgba = if is_dynamic {
        edge.color
    } else {
        resting_edge_rgba(edge.color, uniforms)
    };
    let color = rgba_f32_to_bgra_u8(effective_rgba);
    if color[3] == 0 || edge.width_and_style[0] <= 0.0 {
        return EMPTY_STAMP;
    }
    let p0 = world_to_screen_px(edge.point0, uniforms);
    let p3 = world_to_screen_px(edge.point3, uniforms);
    if !joins_start && !joins_end && edge_extent(edge) * uniforms.zoom < 1.0 {
        return EMPTY_STAMP;
    }
    let stroke_width = (edge.width_and_style[0] * uniforms.scale_params[0]).max(1.0);
    if style < 0.5 {
        draw_software_segment(
            pixels,
            width,
            height,
            clip,
            p0,
            p3,
            stroke_width,
            color,
            &mut stamp,
        );
        return stamp;
    }
    let p1 = world_to_screen_px(edge.point1, uniforms);
    let p2 = world_to_screen_px(edge.point2, uniforms);
    let bend = |first: [f32; 2], middle: [f32; 2], last: [f32; 2]| {
        (first[0] - 2.0 * middle[0] + last[0]).hypot(first[1] - 2.0 * middle[1] + last[1])
    };
    let sharpest = bend(p0, p1, p2).max(bend(p1, p2, p3));
    let segments = ((sharpest * 0.75 / SOFTWARE_CURVE_TOLERANCE_PX)
        .sqrt()
        .ceil() as usize)
        .clamp(1, MAX_SOFTWARE_CURVE_SEGMENTS);
    let mut dash_position = dash_start.map(|start| start * uniforms.zoom);
    let mut prev = p0;
    for step in 1..=segments {
        let t = step as f32 / segments as f32;
        let inv = 1.0 - t;
        let inv2 = inv * inv;
        let t2 = t * t;
        let w0 = inv2 * inv;
        let w1 = 3.0 * inv2 * t;
        let w2 = 3.0 * inv * t2;
        let w3 = t2 * t;
        let next = [
            w0 * p0[0] + w1 * p1[0] + w2 * p2[0] + w3 * p3[0],
            w0 * p0[1] + w1 * p1[1] + w2 * p2[1] + w3 * p3[1],
        ];
        let mut draw = |start: [f32; 2], end: [f32; 2], stamp: &mut StrokeStamp| {
            draw_software_segment(
                pixels,
                width,
                height,
                clip,
                start,
                end,
                stroke_width,
                color,
                stamp,
            );
        };
        match dash_position.as_mut() {
            Some(position) => {
                let length = (next[0] - prev[0]).hypot(next[1] - prev[1]);
                let at = |distance: f32| {
                    let ratio = distance / length;
                    [
                        prev[0] + (next[0] - prev[0]) * ratio,
                        prev[1] + (next[1] - prev[1]) * ratio,
                    ]
                };
                for [start, end] in segment_dashes(*position, length, uniforms.zoom) {
                    if start > 0.0 {
                        stamp = EMPTY_STAMP;
                    }
                    draw(at(start), at(end), &mut stamp);
                }
                *position = (*position + length) % (DASH_PERIOD * uniforms.zoom);
            }
            None => draw(prev, next, &mut stamp),
        }
        prev = next;
    }
    stamp
}

pub(crate) fn edge_dash_style(arc_length: f32) -> f32 {
    let steps = ((arc_length % DASH_PERIOD) * DASH_STEPS_PER_UNIT) as u32;
    EDGE_DASHED * (steps + 1) as f32
}

fn edge_dash_start(packed_style: f32) -> Option<f32> {
    let steps = (packed_style / EDGE_DASHED).floor();
    (steps >= 1.0).then_some((steps - 1.0) / DASH_STEPS_PER_UNIT)
}

fn segment_dashes(position: f32, length: f32, zoom: f32) -> impl Iterator<Item = [f32; 2]> {
    let period = DASH_PERIOD * zoom;
    let count = (position + length) / period;
    let is_solid = !count.is_finite() || count > MAX_SEGMENT_DASHES;
    let last = if is_solid { 0 } else { count as usize };
    (0..=last).filter_map(move |index| {
        if is_solid {
            return Some([0.0, length]);
        }
        let start = index as f32 * period - position;
        let end = (start + DASH_LENGTH * zoom).min(length);
        let start = start.max(0.0);
        (end > start).then_some([start, end])
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "segment rasterizer receives framebuffer, dimensions, clip rect, endpoints, width, color, and the last two stamps"
)]
fn draw_software_segment(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    start: [f32; 2],
    end: [f32; 2],
    stroke_width: f32,
    color: [u8; 4],
    stamp: &mut StrokeStamp,
) {
    let mut recent = std::mem::replace(stamp, EMPTY_STAMP);
    if !start[0].is_finite()
        || !start[1].is_finite()
        || !end[0].is_finite()
        || !end[1].is_finite()
        || !stroke_width.is_finite()
    {
        return;
    }
    let full_dx = end[0] - start[0];
    let full_dy = end[1] - start[1];
    if !full_dx.is_finite() || !full_dy.is_finite() {
        return;
    }
    let (origin_x, origin_y, dx, dy) = if full_dx.abs().max(full_dy.abs()) <= 65_536.0 {
        let min_x = start[0].min(end[0]) - stroke_width;
        let max_x = start[0].max(end[0]) + stroke_width;
        let min_y = start[1].min(end[1]) - stroke_width;
        let max_y = start[1].max(end[1]) + stroke_width;
        if max_x < clip.min_x as f32
            || max_y < clip.min_y as f32
            || min_x >= clip.max_x as f32
            || min_y >= clip.max_y as f32
        {
            return;
        }
        (start[0], start[1], full_dx, full_dy)
    } else {
        let pad = stroke_width.max(1.0).min(8.0) + 2.0;
        let clip_min_x = clip.min_x as f32 - pad;
        let clip_max_x = clip.max_x as f32 + pad;
        let clip_min_y = clip.min_y as f32 - pad;
        let clip_max_y = clip.max_y as f32 + pad;
        let mut t0 = 0.0_f32;
        let mut t1 = 1.0_f32;
        let edges = [
            (-full_dx, start[0] - clip_min_x),
            (full_dx, clip_max_x - start[0]),
            (-full_dy, start[1] - clip_min_y),
            (full_dy, clip_max_y - start[1]),
        ];
        for (p, q) in edges {
            if p == 0.0 {
                if q < 0.0 {
                    return;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    if r > t1 {
                        return;
                    }
                    if r > t0 {
                        t0 = r;
                    }
                } else {
                    if r < t0 {
                        return;
                    }
                    if r < t1 {
                        t1 = r;
                    }
                }
            }
        }
        (
            start[0] + t0 * full_dx,
            start[1] + t0 * full_dy,
            t1 * full_dx - t0 * full_dx,
            t1 * full_dy - t0 * full_dy,
        )
    };
    let is_thick = stroke_width > 1.6;
    let is_flat = dx.abs() >= dy.abs();
    let (along, run, across, rise) = if is_flat {
        (origin_x, dx, origin_y, dy)
    } else {
        (origin_y, dy, origin_x, dx)
    };
    let direction = if run < 0.0 { -1 } else { 1 };
    let (mut first, mut last) = if run < 0.0 {
        (along.floor() as i32, (along + run).ceil() as i32)
    } else {
        (along.ceil() as i32, (along + run).floor() as i32)
    };
    if recent == EMPTY_STAMP {
        first = along.round() as i32;
        if (last - first) * direction < 0 {
            last = first;
        }
    } else {
        let [center, next, ..] = recent;
        let turned = if is_flat {
            center.0 != next.0
        } else {
            center.1 != next.1
        };
        if turned {
            first -= direction;
        }
    }
    let slope = if run == 0.0 { 0.0 } else { rise / run };
    for step in 0..=(last - first) * direction {
        let position = first + step * direction;
        let center = across + (position as f32 - along) * slope;
        let mut covered = stroke_pixels(center, is_thick).map(|(crossing, coverage)| {
            if is_flat {
                (position, crossing, coverage)
            } else {
                (crossing, position, coverage)
            }
        });
        let reachable = if step < 2 {
            recent.len()
        } else {
            STAMP_PIXELS
        };
        for (px, py, coverage) in &mut covered {
            let drawn = recent
                .iter()
                .take(reachable)
                .filter(|(drawn_x, drawn_y, _)| drawn_x == px && drawn_y == py)
                .fold(0.0_f32, |most, (_, _, drawn)| most.max(*drawn));
            if *coverage > drawn {
                let added = *coverage - drawn;
                blend_pixel_clipped(pixels, width, height, clip, *px, *py, color, added);
            } else {
                *coverage = drawn;
            }
        }
        let [center, next, outer] = covered;
        let [last_center, last_next, last_outer, ..] = recent;
        recent = [center, next, outer, last_center, last_next, last_outer];
    }
    *stamp = recent;
}

fn draw_software_arrowhead(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    edge: &EdgeInstance,
    uniforms: &CanvasUniforms,
) {
    let arrow_and_style = edge.width_and_style[1] % EDGE_JOINS_START;
    let length = uniforms.edge_dim_params[2];
    if arrow_and_style < EDGE_ARROW - 0.5 || length <= 0.0 {
        return;
    }
    let is_dynamic = arrow_and_style - EDGE_ARROW >= 1.5;
    let color = rgba_f32_to_bgra_u8(if is_dynamic {
        edge.color
    } else {
        resting_edge_rgba(edge.color, uniforms)
    });
    let tip = world_to_screen_px(edge.point3, uniforms);
    let heading = [edge.point2, edge.point0]
        .into_iter()
        .map(|point| [edge.point3[0] - point[0], edge.point3[1] - point[1]])
        .find(|heading| heading[0].hypot(heading[1]) > 0.001);
    let Some(heading) = heading else {
        return;
    };
    if color[3] == 0 || !tip[0].is_finite() || !tip[1].is_finite() {
        return;
    }
    let norm = heading[0].hypot(heading[1]);
    let forward = [heading[0] / norm, heading[1] / norm];
    let min_x = ((tip[0] - length - 1.0).floor() as i32).max(clip.min_x);
    let max_x = ((tip[0] + length + 1.0).ceil() as i32).min(clip.max_x);
    let min_y = ((tip[1] - length - 1.0).floor() as i32).max(clip.min_y);
    let max_y = ((tip[1] + length + 1.0).ceil() as i32).min(clip.max_y);
    for y in min_y..max_y {
        for x in min_x..max_x {
            let from_tip = [x as f32 - tip[0], y as f32 - tip[1]];
            let behind = -(from_tip[0] * forward[0] + from_tip[1] * forward[1]);
            let aside = (from_tip[1] * forward[0] - from_tip[0] * forward[1]).abs();
            let flank = (aside - behind * ARROW_SPREAD) / ARROW_SPREAD.hypot(1.0);
            let coverage = (0.5 - flank.max(behind - length)).clamp(0.0, 1.0);
            blend_pixel_clipped(pixels, width, height, clip, x, y, color, coverage);
        }
    }
}

fn draw_software_card(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    card: &CardInstance,
    uniforms: &CanvasUniforms,
) {
    let origin = world_to_screen_px([card.bounds[0], card.bounds[1]], uniforms);
    let x0 = origin[0];
    let y0 = origin[1];
    let card_width = card.bounds[2] * uniforms.zoom;
    let card_height = card.bounds[3] * uniforms.zoom;
    if card_width <= 0.0 || card_height <= 0.0 {
        return;
    }
    let min_x = (x0.floor() as i32).max(clip.min_x).max(0);
    let min_y = (y0.floor() as i32).max(clip.min_y).max(0);
    let max_x = ((x0 + card_width).ceil() as i32)
        .min(clip.max_x)
        .min(width as i32);
    let max_y = ((y0 + card_height).ceil() as i32)
        .min(clip.max_y)
        .min(height as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let fill = rgba_f32_to_bgra_u8(card.fill_color);
    let border = rgba_f32_to_bgra_u8(card.border_color);
    let strip = rgba_f32_to_bgra_u8(card.strip_color);
    let scale = uniforms.scale_params[0];
    let raw_radius = if card.params[0] < 0.0 {
        (-card.params[0] * uniforms.zoom).max(1.0)
    } else {
        card.params[0] * uniforms.zoom
    };
    let radius = raw_radius
        .min(card_width * 0.5)
        .min(card_height * 0.5)
        .max(0.0);
    let border_width = (card.params[1] * scale).max(0.0);
    let strip_height = (card.params[3] * scale).max(0.0);
    let half_w = card_width * 0.5;
    let half_h = card_height * 0.5;
    let center_x = x0 + half_w;
    let center_y = y0 + half_h;
    let inner_x = (half_w - radius).max(0.0);
    let inner_y = (half_h - radius).max(0.0);

    let can_fast_interior = fill[3] == 255;
    let safe_top = (y0 + radius.max(strip_height) + border_width + 1.0).ceil() as i32;
    let safe_bottom = (y0 + card_height - radius - border_width - 1.0).floor() as i32;
    let safe_left = ((x0 + border_width + 1.0).ceil() as i32).clamp(min_x, max_x);
    let safe_right = ((x0 + card_width - border_width - 1.0).floor() as i32).clamp(min_x, max_x);

    let shade_card_pixel = |pixels: &mut [u8], px: i32, py: i32, local_y: f32, qy: f32| {
        let fx = px as f32 + 0.5;
        let qx = (fx - center_x).abs() - inner_x;
        let outside_x = qx.max(0.0);
        let outside_y = qy.max(0.0);
        let sdf =
            (outside_x * outside_x + outside_y * outside_y).sqrt() + qx.max(qy).min(0.0) - radius;
        let coverage = (0.5 - sdf).clamp(0.0, 1.0);
        if coverage <= 0.0 {
            return;
        }
        let base_color = if strip_height > 0.0 && strip[3] > 0 && local_y <= strip_height {
            composite_over_bgra(strip, fill)
        } else {
            fill
        };
        let pixel_color = if border_width > 0.0 && border[3] > 0 && sdf > -border_width {
            composite_over_bgra(border, base_color)
        } else {
            base_color
        };
        blend_pixel_clipped(pixels, width, height, clip, px, py, pixel_color, coverage);
    };

    for py in min_y..max_y {
        let fy = py as f32 + 0.5;
        let local_y = fy - y0;
        let qy = (fy - center_y).abs() - inner_y;
        if can_fast_interior && py >= safe_top && py < safe_bottom && safe_left < safe_right {
            for px in min_x..safe_left {
                shade_card_pixel(pixels, px, py, local_y, qy);
            }
            let row_offset = py as usize * width;
            let start = (row_offset + safe_left as usize) * 4;
            let end = (row_offset + safe_right as usize) * 4;
            if let Some(slice) = pixels.get_mut(start..end) {
                for chunk in slice.as_chunks_mut::<4>().0 {
                    chunk.copy_from_slice(&fill);
                }
            }
            for px in safe_right..max_x {
                shade_card_pixel(pixels, px, py, local_y, qy);
            }
            continue;
        }
        for px in min_x..max_x {
            shade_card_pixel(pixels, px, py, local_y, qy);
        }
    }
}

fn draw_software_circle(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    clip: ClipRect,
    circle: &CircleInstance,
    uniforms: &CanvasUniforms,
) {
    let raw_radius = circle.center_and_radius[2];
    if raw_radius < -1.5 && uniforms.scale_params[3] < 0.5 {
        return;
    }
    let scale = uniforms.scale_params[0];
    let radius = if raw_radius < 0.0 {
        uniforms.scale_params[1]
    } else {
        raw_radius * scale
    };
    if radius <= 0.0 {
        return;
    }
    let center = world_to_screen_px(
        [circle.center_and_radius[0], circle.center_and_radius[1]],
        uniforms,
    );
    let cx = center[0];
    let cy = center[1];
    let border_width = circle.center_and_radius[3] * scale;
    let fill = rgba_f32_to_bgra_u8(circle.fill_color);
    let border = rgba_f32_to_bgra_u8(circle.border_color);
    let min_x = ((cx - radius - 1.0).floor() as i32).max(clip.min_x).max(0);
    let min_y = ((cy - radius - 1.0).floor() as i32).max(clip.min_y).max(0);
    let max_x = ((cx + radius + 1.0).ceil() as i32)
        .min(clip.max_x)
        .min(width as i32);
    let max_y = ((cy + radius + 1.0).ceil() as i32)
        .min(clip.max_y)
        .min(height as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    for py in min_y..max_y {
        let dy = py as f32 + 0.5 - cy;
        for px in min_x..max_x {
            let dx = px as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let pixel_color = if border_width > 0.0 && border[3] > 0 && dist > radius - border_width
            {
                composite_over_bgra(border, fill)
            } else {
                fill
            };
            blend_pixel_clipped(pixels, width, height, clip, px, py, pixel_color, coverage);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::panic_any;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::thread;

    use gpui_kit::DynamicTextureId;
    use gpui_kit::DynamicTexturePlatform;
    use gpui_kit::TestAppContext;
    use gpui_kit::set_dynamic_texture_platform;

    use super::*;

    fn test_uniforms(width: f32, height: f32, zoom: f32, scale: f32) -> CanvasUniforms {
        CanvasUniforms {
            viewport_size: [width, height],
            camera_origin: [0.0, 0.0],
            zoom: zoom * scale,
            grid_spacing: 24.0,
            grid_radius: 1.0 * scale,
            show_grid: 1,
            background_color: [0.1, 0.1, 0.12, 1.0],
            grid_color: [0.3, 0.3, 0.35, 1.0],
            scale_params: [scale, 3.0 * scale, 1.0, 1.0],
            edge_dim_params: [1.0, 1.0, 0.0, 0.0],
        }
    }

    #[test]
    fn backend_selection_routes_software_gpu_to_fallback() {
        let software_specs = GpuSpecs {
            is_software_emulated: true,
            device_name: "llvmpipe".to_owned(),
            driver_name: "llvmpipe".to_owned(),
            driver_info: "Mesa".to_owned(),
        };
        assert_eq!(
            select_canvas_backend(Some(&software_specs), None),
            CanvasBackendKind::SoftwareRaster
        );
        assert_eq!(
            select_canvas_backend(Some(&software_specs), Some("wgpu")),
            CanvasBackendKind::WgpuHardware
        );
        let hardware_specs = GpuSpecs {
            is_software_emulated: false,
            device_name: "Apple M3 Max".to_owned(),
            driver_name: "Metal".to_owned(),
            driver_info: String::new(),
        };
        assert_eq!(
            select_canvas_backend(Some(&hardware_specs), None),
            CanvasBackendKind::WgpuHardware
        );
        assert_eq!(
            select_canvas_backend(Some(&hardware_specs), Some("fallback")),
            CanvasBackendKind::GpuiBatched
        );
        assert_eq!(
            select_canvas_backend(Some(&hardware_specs), Some("software")),
            CanvasBackendKind::SoftwareRaster
        );
    }

    #[test]
    fn adapter_selection_matches_preferred_gpu_on_dual_gpu_systems() {
        let adapters = vec![
            (
                "AMD Radeon Pro 560X".to_owned(),
                wgpu::DeviceType::DiscreteGpu,
            ),
            (
                "Intel(R) UHD Graphics 630".to_owned(),
                wgpu::DeviceType::IntegratedGpu,
            ),
            ("llvmpipe".to_owned(), wgpu::DeviceType::Cpu),
        ];
        assert_eq!(
            choose_adapter_index(&adapters, Some("Intel(R) UHD Graphics 630"), false),
            Some(1)
        );
        assert_eq!(
            choose_adapter_index(&adapters, Some("Radeon Pro 560X"), false),
            Some(0)
        );
        assert_eq!(choose_adapter_index(&adapters, None, false), Some(0));
        assert_eq!(
            choose_adapter_index(&adapters, Some("llvmpipe"), false),
            Some(0)
        );
        assert_eq!(
            choose_adapter_index(&adapters, Some("llvmpipe"), true),
            Some(2)
        );
    }

    #[test]
    fn wgpu_canvas_renders_four_passes_and_retains_scene_across_pan_zoom() {
        let Some(mut renderer) = WgpuCanvasRenderer::try_new(None, true) else {
            return;
        };
        let uniforms = test_uniforms(256.0, 128.0, 1.0, 1.0);
        let edges = [EdgeInstance {
            point0: [12.0, 24.0],
            point1: [48.0, 24.0],
            point2: [48.0, 72.0],
            point3: [110.0, 72.0],
            color: [0.3, 0.6, 1.0, 0.9],
            width_and_style: [2.0, 1.0],
        }];
        let cards = [CardInstance {
            bounds: [16.0, 16.0, 64.0, 40.0],
            fill_color: [0.18, 0.19, 0.22, 1.0],
            border_color: [0.4, 0.45, 0.55, 1.0],
            strip_color: [0.2, 0.7, 0.5, 1.0],
            params: [8.0, 1.0, 6.0, 2.0],
        }];
        let circles = [CircleInstance {
            center_and_radius: [80.0, 36.0, 4.0, 1.0],
            fill_color: [0.2, 0.7, 0.5, 1.0],
            border_color: [1.0, 1.0, 1.0, 1.0],
        }];
        let first = renderer.render(&WgpuCanvasFrameInput {
            width: 256,
            height: 128,
            scene_key: 42,
            uniforms,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        assert!(first.is_some());
        assert_eq!(renderer.upload_count, 1);

        let mut panned = uniforms;
        panned.camera_origin = [24.0, -12.0];
        panned.zoom = 1.25;
        let second = renderer.render(&WgpuCanvasFrameInput {
            width: 256,
            height: 128,
            scene_key: 42,
            uniforms: panned,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        assert!(second.is_some());
        assert_eq!(renderer.upload_count, 1);
    }

    #[test]
    fn shared_context_cell_initializes_once_and_shares_pointer() {
        let cell = Arc::new(SharedContextCell::new());
        assert!(matches!(cell.poll(), SharedInitPoll::Uninitialized));
        let initializations = Arc::new(AtomicUsize::new(0));
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let first_cell = cell.clone();
        let first_initializations = initializations.clone();
        let first = thread::spawn(move || {
            first_cell.get_or_init(|| {
                first_initializations.fetch_add(1, Ordering::SeqCst);
                started_sender
                    .send(())
                    .expect("signal initialization start");
                release_receiver
                    .recv()
                    .expect("wait for initialization release");
                Some(String::from("shared"))
            })
        });
        started_receiver.recv().expect("initialization started");
        assert!(matches!(cell.poll(), SharedInitPoll::Pending));

        let second_cell = cell.clone();
        let second_initializations = initializations.clone();
        let (returned_sender, returned_receiver) = mpsc::channel();
        let second = thread::spawn(move || {
            let result = second_cell.get_or_init(|| {
                second_initializations.fetch_add(1, Ordering::SeqCst);
                Some(String::from("unexpected"))
            });
            returned_sender
                .send(result.clone())
                .expect("send second result");
            result
        });
        assert!(returned_receiver.try_recv().is_err());
        release_sender.send(()).expect("release initialization");

        let first_result = first
            .join()
            .expect("first thread")
            .expect("initialized value");
        let second_result = second
            .join()
            .expect("second thread")
            .expect("second initialized value");
        assert!(Arc::ptr_eq(&first_result, &second_result));
        assert_eq!(initializations.load(Ordering::SeqCst), 1);
        assert!(matches!(
            cell.poll(),
            SharedInitPoll::Ready(Some(ready)) if Arc::ptr_eq(&ready, &first_result)
        ));
        let reused = cell.get_or_init(|| {
            initializations.fetch_add(1, Ordering::SeqCst);
            Some(String::from("third"))
        });
        assert!(reused.is_some_and(|shared| Arc::ptr_eq(&shared, &first_result)));
        assert_eq!(initializations.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn shared_context_cell_caches_none_and_recovers_from_panicking_initializer() {
        let cell: Arc<SharedContextCell<u32>> = Arc::new(SharedContextCell::new());
        let none_initializations = Arc::new(AtomicUsize::new(0));
        let first_none = cell.get_or_init(|| {
            none_initializations.fetch_add(1, Ordering::SeqCst);
            None
        });
        assert!(first_none.is_none());
        assert_eq!(none_initializations.load(Ordering::SeqCst), 1);
        assert!(matches!(cell.poll(), SharedInitPoll::Ready(None)));
        let second_none = cell.get_or_init(|| {
            none_initializations.fetch_add(1, Ordering::SeqCst);
            Some(7u32)
        });
        assert!(second_none.is_none());
        assert_eq!(none_initializations.load(Ordering::SeqCst), 1);

        let panicking_cell: Arc<SharedContextCell<u32>> = Arc::new(SharedContextCell::new());
        let waiter_initializations = Arc::new(AtomicUsize::new(0));
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let worker_cell = panicking_cell.clone();
        let worker = thread::spawn(move || {
            worker_cell.get_or_init(|| {
                started_sender
                    .send(())
                    .expect("signal panicking initializer start");
                release_receiver
                    .recv()
                    .expect("wait for panicking initializer release");
                panic_any("simulated shared context initialization failure");
            })
        });
        started_receiver
            .recv()
            .expect("panicking initialization started");
        assert!(matches!(panicking_cell.poll(), SharedInitPoll::Pending));

        let waiter_cell = panicking_cell.clone();
        let waiter_count = waiter_initializations.clone();
        let (waiter_sender, waiter_receiver) = mpsc::channel();
        let waiter = thread::spawn(move || {
            let result = waiter_cell.get_or_init(|| {
                waiter_count.fetch_add(1, Ordering::SeqCst);
                Some(11u32)
            });
            waiter_sender
                .send(result.is_none())
                .expect("send waiter result");
        });
        assert!(waiter_receiver.try_recv().is_err());
        release_sender.send(()).expect("release panicking initializer");
        assert!(worker.join().is_err());
        assert!(waiter_receiver.recv().expect("waiter completed"));
        waiter.join().expect("waiter thread");
        assert_eq!(waiter_initializations.load(Ordering::SeqCst), 0);
        assert!(matches!(panicking_cell.poll(), SharedInitPoll::Ready(None)));
        let after_panic = panicking_cell.get_or_init(|| {
            waiter_initializations.fetch_add(1, Ordering::SeqCst);
            Some(13u32)
        });
        assert!(after_panic.is_none());
        assert_eq!(waiter_initializations.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn wgpu_renderers_from_one_shared_context_render_independently() {
        let Some(shared) = SharedWgpuContext::try_new(None, true) else {
            return;
        };
        let shared = Arc::new(shared);
        let mut first = WgpuCanvasRenderer::from_shared(shared.clone());
        let mut second = WgpuCanvasRenderer::from_shared(shared);
        assert!(Arc::ptr_eq(&first.shared, &second.shared));

        let uniforms = test_uniforms(128.0, 96.0, 1.0, 1.0);
        let first_edges = [EdgeInstance {
            point0: [12.0, 24.0],
            point1: [48.0, 24.0],
            point2: [48.0, 72.0],
            point3: [110.0, 72.0],
            color: [0.3, 0.6, 1.0, 0.9],
            width_and_style: [2.0, 1.0],
        }];
        let second_edges = [EdgeInstance {
            point0: [116.0, 12.0],
            point1: [80.0, 40.0],
            point2: [64.0, 60.0],
            point3: [18.0, 84.0],
            color: [0.9, 0.4, 0.2, 1.0],
            width_and_style: [1.5, 0.0],
        }];
        let first_image = first
            .render(&WgpuCanvasFrameInput {
                width: 128,
                height: 96,
                scene_key: 7,
                uniforms,
                edges: &first_edges,
                cards: &[],
                circles: &[],
            })
            .expect("first shared render");
        assert!(!first_image.as_bytes(0).expect("first frame bytes").is_empty());
        assert_eq!(first.upload_count, 1);
        assert_eq!(second.upload_count, 0);

        let second_image = second
            .render(&WgpuCanvasFrameInput {
                width: 128,
                height: 96,
                scene_key: 8,
                uniforms,
                edges: &second_edges,
                cards: &[],
                circles: &[],
            })
            .expect("second shared render");
        assert!(!second_image.as_bytes(0).expect("second frame bytes").is_empty());
        assert_eq!(second.upload_count, 1);

        let repeated_first = first
            .render(&WgpuCanvasFrameInput {
                width: 128,
                height: 96,
                scene_key: 7,
                uniforms,
                edges: &first_edges,
                cards: &[],
                circles: &[],
            })
            .expect("repeated first render");
        assert!(
            !repeated_first
                .as_bytes(0)
                .expect("repeated frame bytes")
                .is_empty()
        );
        assert_eq!(first.upload_count, 1);
        assert_eq!(second.upload_count, 1);
        assert!(Arc::ptr_eq(&first.shared, &second.shared));
    }

    #[test]
    fn wgpu_incompatible_port_circle_keeps_transparent_interior() {
        let Some(mut renderer) = WgpuCanvasRenderer::try_new(None, true) else {
            return;
        };
        let mut uniforms = test_uniforms(64.0, 64.0, 1.0, 1.0);
        uniforms.show_grid = 0;
        uniforms.background_color = [0.2, 0.4, 0.8, 1.0];
        let circles = [CircleInstance {
            center_and_radius: [32.0, 32.0, 12.0, 2.0],
            fill_color: [0.0, 0.0, 0.0, 0.0],
            border_color: [1.0, 0.0, 0.0, 0.35],
        }];
        let image = renderer
            .render(&WgpuCanvasFrameInput {
                width: 64,
                height: 64,
                scene_key: 99,
                uniforms,
                edges: &[],
                cards: &[],
                circles: &circles,
            })
            .expect("rendered image");
        let bytes = image.as_bytes(0).expect("frame bytes");
        let center_idx = (32 * 64 + 32) * 4;
        let bg = rgba_f32_to_bgra_u8(uniforms.background_color);
        for channel in 0..3 {
            assert!(
                (i16::from(bytes[center_idx + channel]) - i16::from(bg[channel])).abs() <= 2,
                "expected transparent circle interior to preserve background"
            );
        }
    }

    #[test]
    fn software_grid_dots_cover_more_than_one_pixel() {
        let uniforms = CanvasUniforms {
            viewport_size: [8.0, 8.0],
            camera_origin: [0.0, 0.0],
            zoom: 1.0,
            grid_spacing: 16.0,
            grid_radius: 1.0,
            show_grid: 1,
            background_color: [0.0, 0.0, 0.0, 1.0],
            grid_color: [1.0, 1.0, 1.0, 1.0],
            scale_params: [1.0, 3.0, 1.0, 1.0],
            edge_dim_params: [1.0, 1.0, 0.0, 0.0],
        };
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 8,
            height: 8,
            scene_key: 1,
            uniforms,
            edges: &[],
            cards: &[],
            circles: &[],
        })
        .expect("software canvas image");
        let bytes = image.as_bytes(0).expect("first frame");
        assert!(bytes[4] > 0);
        assert!(bytes[8 * 4] > 0);
    }

    #[test]
    fn software_canvas_writes_gpui_bgra_bytes() {
        let uniforms = CanvasUniforms {
            viewport_size: [2.0, 2.0],
            camera_origin: [0.0, 0.0],
            zoom: 1.0,
            grid_spacing: 0.0,
            grid_radius: 0.0,
            show_grid: 0,
            background_color: [1.0, 0.5, 0.25, 1.0],
            grid_color: [0.0, 0.0, 0.0, 0.0],
            scale_params: [1.0, 3.0, 1.0, 1.0],
            edge_dim_params: [1.0, 1.0, 0.0, 0.0],
        };
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 2,
            height: 2,
            scene_key: 1,
            uniforms,
            edges: &[],
            cards: &[],
            circles: &[],
        })
        .expect("software canvas image");
        let bytes = image.as_bytes(0).expect("first frame");
        assert_eq!(&bytes[..4], &[64, 128, 255, 255]);
    }

    #[test]
    fn software_scroll_blit_matches_full_redraw_byte_for_byte() {
        let base_uniforms = test_uniforms(160.0, 120.0, 1.0, 1.0);
        let edges = [
            EdgeInstance {
                point0: [12.0, 20.0],
                point1: [60.0, 20.0],
                point2: [80.0, 96.0],
                point3: [144.0, 96.0],
                color: [0.7, 0.85, 1.0, 0.9],
                width_and_style: [2.0, 1.0],
            },
            EdgeInstance {
                point0: [10.0, 100.0],
                point1: [10.0, 100.0],
                point2: [140.0, 18.0],
                point3: [140.0, 18.0],
                color: [0.9, 0.6, 0.3, 1.0],
                width_and_style: [1.5, 0.0],
            },
        ];
        let cards = [
            CardInstance {
                bounds: [20.5, 18.5, 64.0, 48.0],
                fill_color: [0.18, 0.22, 0.28, 1.0],
                border_color: [0.45, 0.6, 0.9, 1.0],
                strip_color: [0.9, 0.35, 0.3, 1.0],
                params: [6.0, 1.5, 0.0, 3.0],
            },
            CardInstance {
                bounds: [92.0, 54.0, 56.0, 40.0],
                fill_color: [0.22, 0.28, 0.22, 1.0],
                border_color: [0.0, 0.0, 0.0, 0.0],
                strip_color: [0.0, 0.0, 0.0, 0.0],
                params: [-6.0, 0.0, 0.0, 0.0],
            },
        ];
        let circles = [
            CircleInstance {
                center_and_radius: [84.5, 42.5, -1.0, 0.0],
                fill_color: [0.9, 0.8, 0.2, 0.7],
                border_color: [0.0, 0.0, 0.0, 0.0],
            },
            CircleInstance {
                center_and_radius: [92.0, 74.0, 4.5, 1.5],
                fill_color: [0.0, 0.0, 0.0, 0.0],
                border_color: [0.8, 0.2, 0.2, 0.35],
            },
        ];

        let mut incremental = SoftwareCanvasRenderer::default();
        let _ = incremental
            .render(&WgpuCanvasFrameInput {
                width: 160,
                height: 120,
                scene_key: 7,
                uniforms: base_uniforms,
                edges: &edges,
                cards: &cards,
                circles: &circles,
            })
            .expect("initial frame");
        assert_eq!(incremental.full_redraw_count, 1);
        assert_eq!(incremental.scroll_blit_count, 0);

        for (dx, dy) in [
            (13.0_f32, 9.0_f32),
            (-17.0, 11.0),
            (8.0, -14.0),
            (-11.0, -7.0),
        ] {
            let mut panned_uniforms = base_uniforms;
            panned_uniforms.camera_origin = [
                incremental
                    .last_uniforms
                    .map_or(0.0, |u| u.camera_origin[0])
                    + dx,
                incremental
                    .last_uniforms
                    .map_or(0.0, |u| u.camera_origin[1])
                    + dy,
            ];
            let blitted = incremental
                .render(&WgpuCanvasFrameInput {
                    width: 160,
                    height: 120,
                    scene_key: 7,
                    uniforms: panned_uniforms,
                    edges: &edges,
                    cards: &cards,
                    circles: &circles,
                })
                .expect("blitted frame");
            let reference = render_software_canvas(&WgpuCanvasFrameInput {
                width: 160,
                height: 120,
                scene_key: 7,
                uniforms: panned_uniforms,
                edges: &edges,
                cards: &cards,
                circles: &circles,
            })
            .expect("reference frame");
            assert_eq!(
                blitted.as_bytes(0).expect("blitted bytes"),
                reference.as_bytes(0).expect("reference bytes"),
                "scroll-blit mismatch for delta ({dx}, {dy})"
            );
        }
        assert_eq!(incremental.full_redraw_count, 1);
        assert_eq!(incremental.scroll_blit_count, 4);
    }

    #[test]
    fn software_canvas_renders_four_passes() {
        let uniforms = test_uniforms(256.0, 192.0, 0.5, 1.0);
        let edges = [EdgeInstance {
            point0: [16.0, 24.0],
            point1: [80.0, 24.0],
            point2: [120.0, 140.0],
            point3: [220.0, 140.0],
            color: [0.8, 0.85, 0.95, 1.0],
            width_and_style: [2.0, 1.0],
        }];
        let cards = [CardInstance {
            bounds: [20.0, 20.0, 96.0, 64.0],
            fill_color: [0.2, 0.22, 0.28, 1.0],
            border_color: [0.4, 0.6, 0.9, 1.0],
            strip_color: [0.9, 0.4, 0.3, 1.0],
            params: [6.0, 1.5, 0.0, 4.0],
        }];
        let circles = [CircleInstance {
            center_and_radius: [116.0, 52.0, 4.0, 1.0],
            fill_color: [0.9, 0.8, 0.2, 1.0],
            border_color: [0.1, 0.1, 0.12, 1.0],
        }];
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 256,
            height: 192,
            scene_key: 1,
            uniforms,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        assert!(image.is_some());
    }

    #[test]
    #[ignore]
    fn phase3_pan_zoom_microbench() {
        let width = 1280u32;
        let height = 800u32;
        let mut cards = Vec::with_capacity(1000);
        let mut edges = Vec::with_capacity(3000);
        let mut circles = Vec::with_capacity(2000);
        for index in 0..1000 {
            let col = (index % 40) as f32;
            let row = (index / 40) as f32;
            let x = col * 280.0;
            let y = row * 160.0;
            cards.push(CardInstance {
                bounds: [x, y, 220.0, 110.0],
                fill_color: [0.16, 0.17, 0.2, 1.0],
                border_color: [0.35, 0.38, 0.45, 1.0],
                strip_color: [0.25, 0.65, 0.9, 1.0],
                params: [8.0, 1.5, 6.0, 3.0],
            });
            circles.push(CircleInstance {
                center_and_radius: [x, y + 55.0, -1.0, 0.0],
                fill_color: [0.6, 0.65, 0.75, 0.4],
                border_color: [0.0, 0.0, 0.0, 0.0],
            });
            circles.push(CircleInstance {
                center_and_radius: [x + 220.0, y + 55.0, -1.0, 0.0],
                fill_color: [0.6, 0.65, 0.75, 0.4],
                border_color: [0.0, 0.0, 0.0, 0.0],
            });
            for offset in 1..=3 {
                let target = (index + offset) % 1000;
                let tx = (target % 40) as f32 * 280.0;
                let ty = (target / 40) as f32 * 160.0 + 55.0;
                edges.push(EdgeInstance {
                    point0: [x + 220.0, y + 55.0],
                    point1: [x + 300.0, y + 55.0],
                    point2: [tx - 80.0, ty],
                    point3: [tx, ty],
                    color: [0.5, 0.55, 0.65, 0.7],
                    width_and_style: [1.5, 1.0],
                });
            }
        }
        let mut uniforms = test_uniforms(width as f32, height as f32, 0.5, 1.0);
        let mut full_times = Vec::new();
        for step in 0..10 {
            uniforms.camera_origin = [-(step as f32) * 12.0, -(step as f32) * 8.0];
            let started = std::time::Instant::now();
            let _ = render_software_canvas(&WgpuCanvasFrameInput {
                width,
                height,
                scene_key: 1,
                uniforms,
                edges: &edges,
                cards: &cards,
                circles: &circles,
            });
            full_times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        let mut sw = SoftwareCanvasRenderer::default();
        uniforms.camera_origin = [0.0, 0.0];
        let _ = sw.render(&WgpuCanvasFrameInput {
            width,
            height,
            scene_key: 1,
            uniforms,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        let mut blit_times = Vec::new();
        for step in 1..=10 {
            uniforms.camera_origin = [-(step as f32) * 12.0, -(step as f32) * 8.0];
            let started = std::time::Instant::now();
            let _ = sw.render(&WgpuCanvasFrameInput {
                width,
                height,
                scene_key: 1,
                uniforms,
                edges: &edges,
                cards: &cards,
                circles: &circles,
            });
            blit_times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        full_times.sort_by(f64::total_cmp);
        blit_times.sort_by(f64::total_cmp);
        let p95 = |values: &[f64]| values[(values.len() * 95 / 100).min(values.len() - 1)];
        eprintln!(
            "software_full_redraw_p50={:.2}ms software_full_redraw_p95={:.2}ms software_scroll_blit_p50={:.2}ms software_scroll_blit_p95={:.2}ms scroll_blits={}",
            full_times[full_times.len() / 2],
            p95(&full_times),
            blit_times[blit_times.len() / 2],
            p95(&blit_times),
            sw.scroll_blit_count
        );
    }

    #[test]
    fn software_scroll_blit_matches_full_redraw_at_fractional_zoom() {
        let mut uniforms = test_uniforms(240.0, 160.0, 0.7, 1.0);
        let cards = vec![CardInstance {
            bounds: [40.0, 30.0, 140.0, 90.0],
            fill_color: [0.18, 0.2, 0.24, 1.0],
            border_color: [0.4, 0.7, 0.9, 0.5],
            strip_color: [0.2, 0.75, 0.45, 1.0],
            params: [8.0, 2.0, 6.0, 4.0],
        }];
        let mut sw = SoftwareCanvasRenderer::default();
        let _ = sw.render(&WgpuCanvasFrameInput {
            width: 240,
            height: 160,
            scene_key: 11,
            uniforms,
            edges: &[],
            cards: &cards,
            circles: &[],
        });
        uniforms.camera_origin = [-19.0, -13.0];
        let _ = sw.render(&WgpuCanvasFrameInput {
            width: 240,
            height: 160,
            scene_key: 11,
            uniforms,
            edges: &[],
            cards: &cards,
            circles: &[],
        });
        assert_eq!(sw.scroll_blit_count, 1);

        let mut reference = SoftwareCanvasRenderer::default();
        let _ = reference.render(&WgpuCanvasFrameInput {
            width: 240,
            height: 160,
            scene_key: 11,
            uniforms,
            edges: &[],
            cards: &cards,
            circles: &[],
        });
        assert_eq!(sw.pixels, reference.pixels);
    }

    #[test]
    fn software_scroll_blit_bounds_subpixel_drift_by_forcing_full_redraw() {
        let mut uniforms = test_uniforms(120.0, 80.0, 1.0, 1.0);
        let mut sw = SoftwareCanvasRenderer::default();
        let _ = sw.render(&WgpuCanvasFrameInput {
            width: 120,
            height: 80,
            scene_key: 3,
            uniforms,
            edges: &[],
            cards: &[],
            circles: &[],
        });
        assert_eq!(sw.full_redraw_count, 1);
        for step in 1..=4 {
            uniforms.camera_origin = [step as f32 * 5.0004, 0.0];
            let _ = sw.render(&WgpuCanvasFrameInput {
                width: 120,
                height: 80,
                scene_key: 3,
                uniforms,
                edges: &[],
                cards: &[],
                circles: &[],
            });
        }
        assert!(sw.full_redraw_count >= 2);
    }

    #[test]
    fn software_card_composites_translucent_border_over_opaque_fill() {
        let bg = [0.0, 0.0, 0.0, 1.0];
        let mut uniforms = test_uniforms(64.0, 64.0, 1.0, 1.0);
        uniforms.show_grid = 0;
        uniforms.background_color = bg;
        let cards = vec![CardInstance {
            bounds: [10.0, 10.0, 40.0, 40.0],
            fill_color: [1.0, 0.0, 0.0, 1.0],
            border_color: [0.0, 0.0, 1.0, 0.5],
            strip_color: [0.0, 0.0, 0.0, 0.0],
            params: [0.0, 4.0, 0.0, 0.0],
        }];
        let mut sw = SoftwareCanvasRenderer::default();
        let _ = sw.render(&WgpuCanvasFrameInput {
            width: 64,
            height: 64,
            scene_key: 1,
            uniforms,
            edges: &[],
            cards: &cards,
            circles: &[],
        });
        let idx = (11 * 64 + 30) * 4;
        let b = sw.pixels[idx];
        let r = sw.pixels[idx + 2];
        assert!(
            (120..=135).contains(&b),
            "expected blended blue ~128, got {b}"
        );
        assert!(
            (120..=135).contains(&r),
            "expected blended red ~128, got {r}"
        );
    }

    fn software_edge_red(edges: &[EdgeInstance], edge_dim_params: [f32; 4], zoom: f32) -> u8 {
        let mut uniforms = test_uniforms(64.0, 64.0, zoom, 1.0);
        uniforms.show_grid = 0;
        uniforms.background_color = [0.0, 0.0, 0.0, 1.0];
        uniforms.edge_dim_params = edge_dim_params;
        let mut software = SoftwareCanvasRenderer::default();
        assert!(
            software
                .render(&WgpuCanvasFrameInput {
                    width: 64,
                    height: 64,
                    scene_key: 1,
                    uniforms,
                    edges,
                    cards: &[],
                    circles: &[],
                })
                .is_some()
        );
        software
            .pixels
            .chunks_exact(4)
            .map(|pixel| pixel[2])
            .max()
            .unwrap_or_default()
    }

    fn horizontal_edge(length: f32, strength: f32, style: f32) -> EdgeInstance {
        EdgeInstance {
            point0: [8.0, 16.0],
            point1: [8.0, 16.0],
            point2: [8.0 + length, 16.0],
            point3: [8.0 + length, 16.0],
            color: [1.0, 1.0, 1.0, strength],
            width_and_style: [4.0, style],
        }
    }

    #[test]
    fn software_stacked_dimmed_edges_do_not_add_up() {
        let single = software_edge_red(&[horizontal_edge(40.0, 0.4, 0.0)], [1.0; 4], 1.0);
        let stacked = software_edge_red(&[horizontal_edge(40.0, 0.4, 0.0); 20], [1.0; 4], 1.0);
        assert!((100..=104).contains(&single));
        assert_eq!(stacked, single);
    }

    #[test]
    fn software_far_zoom_fades_weak_edges_and_keeps_strong_and_active_edges() {
        let faded = [1.0, 0.0, 0.0, 0.0];
        let weak = horizontal_edge(40.0, 0.4, 0.0);
        assert!((39..=43).contains(&software_edge_red(&[weak], faded, 1.0)));
        assert_eq!(
            software_edge_red(&[horizontal_edge(40.0, 0.2, 0.0)], faded, 1.0),
            0
        );
        assert_eq!(
            software_edge_red(&[horizontal_edge(40.0, 1.0, 0.0)], faded, 1.0),
            255
        );
        assert!(
            (100..=104).contains(&software_edge_red(
                &[horizontal_edge(40.0, 0.4, 2.0)],
                faded,
                1.0
            ))
        );
    }

    #[test]
    fn software_skips_edges_shorter_than_a_pixel() {
        let short = [horizontal_edge(4.0, 1.0, 0.0)];
        assert_eq!(software_edge_red(&short, [1.0; 4], 0.2), 0);
        assert!(software_edge_red(&short, [1.0; 4], 0.5) > 0);
    }

    #[test]
    fn arrowhead_widens_the_target_end_and_hides_without_a_length() {
        let edges = [EdgeInstance {
            point0: [8.0, 32.0],
            point1: [24.0, 32.0],
            point2: [40.0, 32.0],
            point3: [56.0, 32.0],
            color: [1.0, 1.0, 1.0, 1.0],
            width_and_style: [2.0, 1.0 + EDGE_ARROW],
        }];
        let mut hardware = WgpuCanvasRenderer::try_new(None, true);
        for (scene_key, length) in [(1, 10.0), (2, 0.0)] {
            let mut uniforms = test_uniforms(64.0, 64.0, 1.0, 1.0);
            uniforms.show_grid = 0;
            uniforms.background_color = [0.0, 0.0, 0.0, 1.0];
            uniforms.edge_dim_params = [1.0, 1.0, length, 0.0];
            let input = WgpuCanvasFrameInput {
                width: 64,
                height: 64,
                scene_key,
                uniforms,
                edges: &edges,
                cards: &[],
                circles: &[],
            };
            let software = render_software_canvas(&input).expect("software image");
            let rendered = hardware
                .as_mut()
                .map(|renderer| renderer.render(&input).expect("hardware image"));
            for image in std::iter::once(software).chain(rendered) {
                let bytes = image.as_bytes(0).expect("frame bytes");
                let lit = |x: usize, y: usize| bytes[(y * 64 + x) * 4] > 128;
                assert!(lit(48, 32));
                assert_eq!(lit(48, 29), length > 0.0);
                assert_eq!(lit(48, 34), length > 0.0);
                assert!(!lit(40, 29));
                assert!(!lit(12, 29));
            }
        }
    }

    const FLAT_CURVE: [(f32, f32); 4] =
        [(8.0, 24.0), (160.0, 24.0), (160.0, 72.0), (312.0, 72.0)];
    const STEEP_CURVE: [(f32, f32); 4] =
        [(8.0, 8.0), (108.0, 8.0), (108.0, 308.0), (208.0, 308.0)];

    fn joined_translucent_pieces(curve: [(f32, f32); 4], width: f32) -> Vec<EdgeInstance> {
        let curve = curve.map(|(x, y)| crate::contracts::Point::new(x, y));
        let pieces: Vec<_> = crate::edge_path::cubic_pieces(curve).collect();
        let last = pieces.len() - 1;
        assert!(last > 0);
        pieces
            .into_iter()
            .enumerate()
            .map(|(index, [start, control_a, control_b, end])| {
                let joins_start = if index > 0 { EDGE_JOINS_START } else { 0.0 };
                let joins_end = if index < last { EDGE_JOINS_END } else { 0.0 };
                EdgeInstance {
                    point0: [start.x, start.y],
                    point1: [control_a.x, control_a.y],
                    point2: [control_b.x, control_b.y],
                    point3: [end.x, end.y],
                    color: [1.0, 1.0, 1.0, 0.4],
                    width_and_style: [width, 1.0 + joins_start + joins_end],
                }
            })
            .collect()
    }

    fn brightest_in_columns(bytes: &[u8]) -> Vec<u8> {
        (12..308)
            .map(|x| {
                (0..96)
                    .map(|y| bytes[(y * 320 + x) * 4])
                    .max()
                    .unwrap_or_default()
            })
            .collect()
    }

    fn joined_pieces_uniforms(height: f32) -> CanvasUniforms {
        let mut uniforms = test_uniforms(320.0, height, 1.0, 1.0);
        uniforms.show_grid = 0;
        uniforms.background_color = [0.0, 0.0, 0.0, 1.0];
        uniforms
    }

    #[test]
    fn dashes_continue_across_pieces_without_brighter_dots() {
        let piece = |start: f32, end: f32, style: f32| {
            let third = (end - start) / 3.0;
            EdgeInstance {
                point0: [start, 32.0],
                point1: [start + third, 32.0],
                point2: [end - third, 32.0],
                point3: [end, 32.0],
                color: [1.0, 1.0, 1.0, 0.4],
                width_and_style: [2.0, style],
            }
        };
        let edges = [
            piece(8.0, 54.0, 3.0 + EDGE_JOINS_END + edge_dash_style(0.0)),
            piece(54.0, 120.0, 3.0 + EDGE_JOINS_START + edge_dash_style(46.0)),
        ];
        let mut uniforms = test_uniforms(128.0, 64.0, 1.0, 1.0);
        uniforms.show_grid = 0;
        uniforms.background_color = [0.0, 0.0, 0.0, 1.0];
        let input = WgpuCanvasFrameInput {
            width: 128,
            height: 64,
            scene_key: 1,
            uniforms,
            edges: &edges,
            cards: &[],
            circles: &[],
        };
        let software = render_software_canvas(&input).expect("software image");
        let hardware = WgpuCanvasRenderer::try_new(None, true)
            .map(|mut renderer| renderer.render(&input).expect("hardware image"));
        for image in std::iter::once(software).chain(hardware) {
            let bytes = image.as_bytes(0).expect("frame bytes");
            let brightness = |x: usize| bytes[(32 * 128 + x) * 4];
            for dash in 0..8 {
                assert!((92..=112).contains(&brightness(12 + dash * 14)));
                assert_eq!(brightness(19 + dash * 14), 0);
            }
        }
    }

    #[test]
    fn segment_dashes_stay_bounded_on_huge_segments() {
        let dashes: Vec<[f32; 2]> = segment_dashes(4.0, 20.0, 1.0).collect();
        assert_eq!(dashes, vec![[0.0, 4.0], [10.0, 18.0]]);
        for length in [1.0e8, f32::INFINITY, f32::NAN] {
            assert_eq!(segment_dashes(0.0, length, 1.0).count(), 1);
        }
        assert_eq!(segment_dashes(0.0, 0.0, 1.0).count(), 0);
    }

    #[test]
    fn software_joined_pieces_leave_no_brighter_dots() {
        for width in [1.0, 2.0] {
            let edges = joined_translucent_pieces(FLAT_CURVE, width);
            let image = render_software_canvas(&WgpuCanvasFrameInput {
                width: 320,
                height: 96,
                scene_key: 1,
                uniforms: joined_pieces_uniforms(96.0),
                edges: &edges,
                cards: &[],
                circles: &[],
            })
            .expect("software image");
            let columns = brightest_in_columns(image.as_bytes(0).expect("frame bytes"));
            assert!(columns.iter().all(|value| (45..=103).contains(value)));
        }
    }

    #[test]
    fn software_thick_edge_keeps_a_solid_core_at_every_offset() {
        for offset in [0.0, 0.25, 0.5, 0.75, 0.95] {
            let mut edge = horizontal_edge(48.0, 1.0, 1.0);
            for point in [
                &mut edge.point0,
                &mut edge.point1,
                &mut edge.point2,
                &mut edge.point3,
            ] {
                point[1] += offset;
            }
            edge.color = [1.0, 1.0, 1.0, 1.0];
            edge.width_and_style[0] = 2.0;
            let mut uniforms = test_uniforms(64.0, 64.0, 1.0, 1.0);
            uniforms.show_grid = 0;
            uniforms.background_color = [0.0, 0.0, 0.0, 1.0];
            let image = render_software_canvas(&WgpuCanvasFrameInput {
                width: 64,
                height: 64,
                scene_key: 1,
                uniforms,
                edges: &[edge],
                cards: &[],
                circles: &[],
            })
            .expect("software image");
            let bytes = image.as_bytes(0).expect("frame bytes");
            let column: Vec<u32> = (0..64)
                .map(|y| u32::from(bytes[(y * 64 + 32) * 4]))
                .collect();
            assert_eq!(column.iter().max(), Some(&255));
            assert!((505..=515).contains(&column.iter().sum::<u32>()));
        }
    }

    #[test]
    fn software_curve_turning_past_the_diagonal_has_no_notch() {
        let mut edges = joined_translucent_pieces(STEEP_CURVE, 1.0);
        for edge in &mut edges {
            edge.color[3] = 1.0;
        }
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 320,
            height: 320,
            scene_key: 1,
            uniforms: joined_pieces_uniforms(320.0),
            edges: &edges,
            cards: &[],
            circles: &[],
        })
        .expect("software image");
        let bytes = image.as_bytes(0).expect("frame bytes");
        let centers: Vec<f32> = (10..306)
            .map(|y| {
                let (light, weighted) = (0..320).fold((0.0, 0.0), |(light, weighted), x| {
                    let value = f32::from(bytes[(y * 320 + x) * 4]);
                    (light + value, weighted + value * x as f32)
                });
                assert!(light > 0.0);
                weighted / light
            })
            .collect();
        let curve = |t: f32| {
            let inverse = 1.0 - t;
            let weights = [
                inverse * inverse * inverse,
                3.0 * inverse * inverse * t,
                3.0 * inverse * t * t,
                t * t * t,
            ];
            weights
                .iter()
                .zip(STEEP_CURVE)
                .fold((0.0, 0.0), |(x, y), (weight, point)| {
                    (x + weight * point.0, y + weight * point.1)
                })
        };
        for step in 0..=1000 {
            let (x, y) = curve(step as f32 / 1000.0);
            let (before, after) = (curve(step as f32 / 1000.0 - 0.001), (x, y));
            let is_steep = (after.1 - before.1).abs() > 0.7 * (after.0 - before.0).abs();
            if is_steep && (y - y.round()).abs() < 0.05 && (12.0..304.0).contains(&y) {
                let center = centers[y.round() as usize - 10];
                assert!((center - x).abs() < 0.8, "row {y}: {center} instead of {x}");
            }
        }
    }

    #[test]
    fn software_curve_has_no_gap_at_any_offset() {
        let mut weakest = [f32::INFINITY; 2];
        for case in 0..64 {
            let shift = |step: usize| (step % 4) as f32 * 0.25;
            let mut curve = STEEP_CURVE.map(|(x, y)| (x + shift(case), y * 0.9 + shift(case / 4)));
            if case / 16 % 2 == 1 {
                curve.reverse();
            }
            let mut edges = joined_translucent_pieces(curve, (1 + case / 32) as f32);
            for edge in &mut edges {
                edge.color[3] = 1.0;
            }
            let image = render_software_canvas(&WgpuCanvasFrameInput {
                width: 320,
                height: 320,
                scene_key: 1,
                uniforms: joined_pieces_uniforms(320.0),
                edges: &edges,
                cards: &[],
                circles: &[],
            })
            .expect("software image");
            let bytes = image.as_bytes(0).expect("frame bytes");
            let light = |x: usize, y: usize| f32::from(bytes[(y * 320 + x) * 4]) / 255.0;
            let [start, control_a, control_b, end] =
                curve.map(|(x, y)| crate::contracts::Point::new(x, y));
            for step in 5..=995 {
                let t = step as f32 / 1000.0;
                let at = crate::edge_path::cubic_point(start, control_a, control_b, end, t);
                let (x, y) = (at.x as usize, at.y as usize);
                let (right, below) = (at.x.fract(), at.y.fract());
                let seen = (light(x, y) * (1.0 - right) + light(x + 1, y) * right) * (1.0 - below)
                    + (light(x, y + 1) * (1.0 - right) + light(x + 1, y + 1) * right) * below;
                weakest[case / 32] = weakest[case / 32].min(seen);
            }
        }
        assert!(weakest[0] > 0.4 && weakest[1] > 0.7, "{weakest:?}");
    }

    #[test]
    fn software_curve_turning_past_the_diagonal_leaves_no_brighter_dots() {
        let edges = joined_translucent_pieces(STEEP_CURVE, 2.0);
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 320,
            height: 320,
            scene_key: 1,
            uniforms: joined_pieces_uniforms(320.0),
            edges: &edges,
            cards: &[],
            circles: &[],
        })
        .expect("software image");
        let brightest = image
            .as_bytes(0)
            .expect("frame bytes")
            .iter()
            .step_by(4)
            .max();
        assert!(brightest.is_some_and(|value| (90..=105).contains(value)));
    }

    #[test]
    fn wgpu_joined_pieces_leave_no_brighter_dots_or_gaps() {
        let Some(mut renderer) = WgpuCanvasRenderer::try_new(None, true) else {
            return;
        };
        let edges = joined_translucent_pieces(FLAT_CURVE, 4.0);
        let image = renderer
            .render(&WgpuCanvasFrameInput {
                width: 320,
                height: 96,
                scene_key: 1,
                uniforms: joined_pieces_uniforms(96.0),
                edges: &edges,
                cards: &[],
                circles: &[],
            })
            .expect("rendered image");
        let columns = brightest_in_columns(image.as_bytes(0).expect("frame bytes"));
        assert!(columns.iter().all(|value| (95..=105).contains(value)));
    }

    #[test]
    fn detect_integer_pan_rejects_extreme_negative_camera_jump_without_overflow() {
        let mut uniforms = test_uniforms(64.0, 64.0, 1.0, 1.0);
        let mut sw = SoftwareCanvasRenderer::default();
        let _ = sw.render(&WgpuCanvasFrameInput {
            width: 64,
            height: 64,
            scene_key: 1,
            uniforms,
            edges: &[],
            cards: &[],
            circles: &[],
        });
        uniforms.camera_origin[0] = -1.0e12;
        let input = WgpuCanvasFrameInput {
            width: 64,
            height: 64,
            scene_key: 1,
            uniforms,
            edges: &[],
            cards: &[],
            circles: &[],
        };
        let dynamic_key = sw.last_dynamic_key.expect("dynamic key recorded");
        assert_eq!(sw.detect_integer_pan(&input, dynamic_key), None);
    }

    #[test]
    fn staging_wait_is_bounded_and_reports_map_and_device_failures() {
        let (_pending, receiver) = mpsc::channel();
        assert_eq!(
            wait_for_staging_map(&receiver, Duration::from_millis(2), || Ok::<(), ()>(())),
            Err(ReadbackError::TimedOut)
        );
        assert_eq!(
            wait_for_staging_map(&receiver, READBACK_TIMEOUT, || Err::<(), ()>(())),
            Err(ReadbackError::Failed)
        );

        let (sender, receiver) = mpsc::channel();
        let mut polls = 0;
        let mapped = wait_for_staging_map(&receiver, READBACK_TIMEOUT, || {
            polls += 1;
            if polls == 3 {
                sender.send(Ok(())).expect("signal mapped buffer");
            }
            Ok::<(), ()>(())
        });
        assert_eq!(mapped, Ok(()));
        assert_eq!(polls, 3);

        sender
            .send(Err(wgpu::BufferAsyncError))
            .expect("signal failed mapping");
        let mut polls = 0;
        let rejected = wait_for_staging_map(&receiver, READBACK_TIMEOUT, || {
            polls += 1;
            Ok::<(), ()>(())
        });
        assert_eq!(rejected, Err(ReadbackError::Failed));
        assert_eq!(polls, 0, "a rejected mapping must not poll a lost device");
        drop(sender);
        assert_eq!(
            wait_for_staging_map(&receiver, READBACK_TIMEOUT, || Ok::<(), ()>(())),
            Err(ReadbackError::Failed)
        );
    }

    #[test]
    fn staging_rows_drop_alignment_padding() {
        let source = [1, 1, 1, 1, 9, 9, 2, 2, 2, 2, 9, 9];
        let mut pixels = [0; 8];
        copy_visible_rows(&source, 6, 4, &mut pixels);
        assert_eq!(pixels, [1, 1, 1, 1, 2, 2, 2, 2]);
    }

    #[test]
    fn wgpu_canvas_renders_again_after_an_abandoned_readback() {
        let Some(mut renderer) = WgpuCanvasRenderer::try_new(None, true) else {
            return;
        };
        let input = WgpuCanvasFrameInput {
            width: 60,
            height: 32,
            scene_key: 5,
            uniforms: test_uniforms(60.0, 32.0, 1.0, 1.0),
            edges: &[],
            cards: &[],
            circles: &[],
        };
        renderer
            .submit_frame(&input, &DynamicCanvasOverlay::default())
            .expect("submitted frame");
        let target = renderer.target.as_ref().expect("offscreen target");
        target
            .staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, |_| {});
        renderer.discard_target(ReadbackError::TimedOut);
        assert!(renderer.target.is_none());
        assert!(renderer.last_readback_warning.is_some());

        assert!(renderer.render(&input).is_some());
        assert!(renderer.render(&input).is_some());
    }

    static REJECT_TEXTURE_UPDATES: AtomicBool = AtomicBool::new(false);

    struct RejectingTexturePlatform;

    impl DynamicTexturePlatform for RejectingTexturePlatform {
        fn create_texture(
            &self,
            _id: DynamicTextureId,
            _size: GpuiSize<DevicePixels>,
            _bytes: &[u8],
        ) -> gpui_kit::Result<()> {
            Ok(())
        }

        fn update_texture(
            &self,
            _id: DynamicTextureId,
            _bounds: Bounds<DevicePixels>,
            _bytes: &[u8],
        ) -> gpui_kit::Result<()> {
            if REJECT_TEXTURE_UPDATES.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("staging queue is full").into());
            }
            Ok(())
        }

        fn remove_texture(&self, _id: DynamicTextureId) {}
    }

    #[gpui_kit::test]
    fn rejected_texture_update_keeps_the_texture_until_failures_persist(cx: &mut TestAppContext) {
        set_dynamic_texture_platform(Arc::new(RejectingTexturePlatform));
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            let pixels = [0; 2 * 2 * 4];
            let mut slot = PersistentTexture::default();
            let Some(TextureUpload::Current(first)) = slot.upload(window, 2, 2, &pixels, 8) else {
                panic!("texture creation");
            };
            assert!(matches!(
                slot.upload(window, 2, 2, &pixels, 8),
                Some(TextureUpload::Current(texture)) if texture == first
            ));

            REJECT_TEXTURE_UPDATES.store(true, Ordering::SeqCst);
            for _ in 1..MAX_REJECTED_TEXTURE_UPDATES {
                assert!(matches!(
                    slot.upload(window, 2, 2, &pixels, 8),
                    Some(TextureUpload::Stale(texture)) if texture == first
                ));
            }
            let Some(TextureUpload::Current(recreated)) = slot.upload(window, 2, 2, &pixels, 8)
            else {
                panic!("texture recreation");
            };
            assert_ne!(recreated, first);
            REJECT_TEXTURE_UPDATES.store(false, Ordering::SeqCst);

            let Some(TextureUpload::Current(resized)) = slot.upload(window, 1, 2, &pixels, 4)
            else {
                panic!("texture resize");
            };
            assert_ne!(resized, recreated);
        });
    }
}
