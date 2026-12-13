use std::sync::Arc;

use bytemuck::Pod;
use bytemuck::Zeroable;
use gpui_kit::GpuSpecs;
use gpui_kit::Hsla;
use gpui_kit::RenderImage;
use gpui_kit::Rgba;
use image::Frame;
use image::RgbaImage;
use tracing::debug;

const SHADER_SOURCE: &str = include_str!("canvas_shaders.wgsl");
const BACKEND_ENV_VAR: &str = "OPENFLOW_CANVAS_BACKEND";
pub(crate) const MAX_OFFSCREEN_DIMENSION: u32 = 4096;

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
    pub(crate) uniforms: CanvasUniforms,
    pub(crate) edges: &'a [EdgeInstance],
    pub(crate) cards: &'a [CardInstance],
    pub(crate) circles: &'a [CircleInstance],
}

struct OffscreenTarget {
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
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
}

pub(crate) struct WgpuCanvasRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    grid_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    card_pipeline: wgpu::RenderPipeline,
    circle_pipeline: wgpu::RenderPipeline,
    edge_buffer: Option<ReusableInstanceBuffer>,
    card_buffer: Option<ReusableInstanceBuffer>,
    circle_buffer: Option<ReusableInstanceBuffer>,
    target: Option<OffscreenTarget>,
}

impl WgpuCanvasRenderer {
    pub(crate) fn try_new_hardware() -> Option<Self> {
        Self::try_new(false)
    }

    fn try_new(allow_software_adapter: bool) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let info = adapter.get_info();
        let is_hardware = matches!(
            info.device_type,
            wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
        );
        if !allow_software_adapter && !is_hardware {
            debug!(
                adapter = info.name.as_str(),
                device_type = ?info.device_type,
                "skipping non-hardware wgpu adapter for canvas"
            );
            return None;
        }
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
        }))
        .ok()?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("openflow-canvas-shaders"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("openflow-canvas-uniforms"),
            size: std::mem::size_of::<CanvasUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("openflow-canvas-uniform-bind-group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("openflow-canvas-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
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
            device,
            queue,
            uniform_buffer,
            uniform_bind_group,
            grid_pipeline,
            edge_pipeline,
            card_pipeline,
            circle_pipeline,
            edge_buffer: None,
            card_buffer: None,
            circle_buffer: None,
            target: None,
        })
    }

    pub(crate) fn render(&mut self, input: &WgpuCanvasFrameInput<'_>) -> Option<Arc<RenderImage>> {
        let width = input.width.clamp(1, MAX_OFFSCREEN_DIMENSION);
        let height = input.height.clamp(1, MAX_OFFSCREEN_DIMENSION);
        self.ensure_target(width, height);
        let target = self.target.as_ref()?;

        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&input.uniforms));

        let edge_bytes = ReusableInstanceBuffer::upload(
            &mut self.edge_buffer,
            &self.device,
            &self.queue,
            "openflow-canvas-edges",
            input.edges,
        );
        let card_bytes = ReusableInstanceBuffer::upload(
            &mut self.card_buffer,
            &self.device,
            &self.queue,
            "openflow-canvas-cards",
            input.cards,
        );
        let circle_bytes = ReusableInstanceBuffer::upload(
            &mut self.circle_buffer,
            &self.device,
            &self.queue,
            "openflow-canvas-circles",
            input.circles,
        );

        let mut encoder = self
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
            pass.set_pipeline(&self.grid_pipeline);
            pass.draw(0..3, 0..1);

            if edge_bytes > 0
                && let Some(slot) = &self.edge_buffer
            {
                pass.set_pipeline(&self.edge_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..edge_bytes));
                pass.draw(0..6, 0..input.edges.len() as u32);
            }
            if card_bytes > 0
                && let Some(slot) = &self.card_buffer
            {
                pass.set_pipeline(&self.card_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..card_bytes));
                pass.draw(0..6, 0..input.cards.len() as u32);
            }
            if circle_bytes > 0
                && let Some(slot) = &self.circle_buffer
            {
                pass.set_pipeline(&self.circle_pipeline);
                pass.set_vertex_buffer(0, slot.buffer.slice(..circle_bytes));
                pass.draw(0..6, 0..input.circles.len() as u32);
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

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = target.staging.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            if let Err(error) = sender.send(result) {
                debug!(?error, "canvas staging receiver dropped");
            }
        });
        if self
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .is_err()
        {
            return None;
        }
        let map_result = receiver.recv().ok()?;
        if map_result.is_err() {
            return None;
        }

        let Ok(mapped) = slice.get_mapped_range() else {
            target.staging.unmap();
            return None;
        };
        let unpadded_bytes_per_row = (target.width * 4) as usize;
        let padded_bytes_per_row = target.padded_bytes_per_row as usize;
        let mut pixels = vec![0u8; unpadded_bytes_per_row * target.height as usize];
        for row in 0..target.height as usize {
            let src_start = row * padded_bytes_per_row;
            let dst_start = row * unpadded_bytes_per_row;
            if let (Some(src), Some(dst)) = (
                mapped.get(src_start..src_start + unpadded_bytes_per_row),
                pixels.get_mut(dst_start..dst_start + unpadded_bytes_per_row),
            ) {
                dst.copy_from_slice(src);
            }
        }
        drop(mapped);
        target.staging.unmap();

        let image_buffer = RgbaImage::from_raw(target.width, target.height, pixels)?;
        let frame = Frame::new(image_buffer);
        Some(Arc::new(RenderImage::new(vec![frame])))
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
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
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
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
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

pub(crate) fn render_software_canvas(input: &WgpuCanvasFrameInput<'_>) -> Option<Arc<RenderImage>> {
    if input.width == 0 || input.height == 0 {
        return None;
    }
    let width = input.width as usize;
    let height = input.height as usize;
    let pixel_count = width.checked_mul(height)?;
    let byte_count = pixel_count.checked_mul(4)?;
    let bg = rgba_f32_to_bgra_u8(input.uniforms.background_color);
    let mut pixels = vec![0u8; byte_count];
    for chunk in pixels.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&bg);
    }

    if input.uniforms.show_grid != 0 && input.uniforms.grid_spacing > 0.0 {
        draw_software_grid(&mut pixels, width, height, &input.uniforms);
    }
    for edge in input.edges {
        draw_software_edge(&mut pixels, width, height, edge);
    }
    for card in input.cards {
        draw_software_card(&mut pixels, width, height, card);
    }
    for circle in input.circles {
        draw_software_circle(&mut pixels, width, height, circle);
    }

    let image_buffer = RgbaImage::from_raw(input.width, input.height, pixels)?;
    let frame = Frame::new(image_buffer);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

fn rgba_f32_to_bgra_u8(color: [f32; 4]) -> [u8; 4] {
    let red = (color[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let green = (color[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let blue = (color[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let alpha = (color[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    [blue, green, red, alpha]
}

fn blend_pixel(
    pixels: &mut [u8],
    width: usize,
    x: i32,
    y: i32,
    height: usize,
    color: [u8; 4],
    coverage: f32,
) {
    if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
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
    dst[0] = (f32::from(color[0]) * alpha + f32::from(dst[0]) * inv).round() as u8;
    dst[1] = (f32::from(color[1]) * alpha + f32::from(dst[1]) * inv).round() as u8;
    dst[2] = (f32::from(color[2]) * alpha + f32::from(dst[2]) * inv).round() as u8;
    dst[3] = (255.0 * alpha + f32::from(dst[3]) * inv).min(255.0).round() as u8;
}

fn draw_software_grid(pixels: &mut [u8], width: usize, height: usize, uniforms: &CanvasUniforms) {
    let mut step = uniforms.grid_spacing * uniforms.zoom;
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    while step < 12.0 {
        step *= 2.0;
    }
    let color = rgba_f32_to_bgra_u8(uniforms.grid_color);
    let radius = uniforms.grid_radius.max(0.75);
    let start_x = uniforms.camera_origin[0].rem_euclid(step);
    let start_y = uniforms.camera_origin[1].rem_euclid(step);
    let width_f = width as f32;
    let height_f = height as f32;
    let mut y = start_y;
    while y < height_f {
        let mut x = start_x;
        while x < width_f {
            let cx = x.round() as i32;
            let cy = y.round() as i32;
            if radius <= 0.5 {
                blend_pixel(pixels, width, cx, cy, height, color, 1.0);
            } else {
                let bound = radius.ceil() as i32;
                for dy in -bound..=bound {
                    for dx in -bound..=bound {
                        let dist = ((dx * dx + dy * dy) as f32).sqrt();
                        let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
                        if coverage > 0.0 {
                            blend_pixel(pixels, width, cx + dx, cy + dy, height, color, coverage);
                        }
                    }
                }
            }
            x += step;
        }
        y += step;
    }
}

fn draw_software_edge(pixels: &mut [u8], width: usize, height: usize, edge: &EdgeInstance) {
    let color = rgba_f32_to_bgra_u8(edge.color);
    if color[3] == 0 {
        return;
    }
    let stroke_width = edge.width_and_style[0].max(1.0);
    if edge.width_and_style[1] < 0.5 {
        draw_software_segment(
            pixels,
            width,
            height,
            edge.point0,
            edge.point3,
            stroke_width,
            color,
        );
        return;
    }
    let dx = edge.point3[0] - edge.point0[0];
    let dy = edge.point3[1] - edge.point0[1];
    let chord = (dx * dx + dy * dy).sqrt();
    let segments = if chord < 40.0 {
        3
    } else if chord < 140.0 {
        6
    } else {
        10
    };
    let mut prev = edge.point0;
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
            w0 * edge.point0[0] + w1 * edge.point1[0] + w2 * edge.point2[0] + w3 * edge.point3[0],
            w0 * edge.point0[1] + w1 * edge.point1[1] + w2 * edge.point2[1] + w3 * edge.point3[1],
        ];
        draw_software_segment(pixels, width, height, prev, next, stroke_width, color);
        prev = next;
    }
}

fn draw_software_segment(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    start: [f32; 2],
    end: [f32; 2],
    stroke_width: f32,
    color: [u8; 4],
) {
    let min_x = start[0].min(end[0]) - stroke_width;
    let max_x = start[0].max(end[0]) + stroke_width;
    let min_y = start[1].min(end[1]) - stroke_width;
    let max_y = start[1].max(end[1]) + stroke_width;
    if max_x < 0.0 || max_y < 0.0 || min_x >= width as f32 || min_y >= height as f32 {
        return;
    }
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    let inv_steps = 1.0 / steps as f32;
    let step_x = dx * inv_steps;
    let step_y = dy * inv_steps;
    let thick = stroke_width > 1.6;
    let mut x = start[0];
    let mut y = start[1];
    for _ in 0..=steps {
        let ix = x.floor() as i32;
        let iy = y.floor() as i32;
        let fx = x - ix as f32;
        let fy = y - iy as f32;
        if dx.abs() >= dy.abs() {
            blend_pixel(pixels, width, ix, iy, height, color, 1.0 - fy);
            blend_pixel(pixels, width, ix, iy + 1, height, color, fy);
            if thick {
                blend_pixel(pixels, width, ix, iy - 1, height, color, 0.5);
            }
        } else {
            blend_pixel(pixels, width, ix, iy, height, color, 1.0 - fx);
            blend_pixel(pixels, width, ix + 1, iy, height, color, fx);
            if thick {
                blend_pixel(pixels, width, ix - 1, iy, height, color, 0.5);
            }
        }
        x += step_x;
        y += step_y;
    }
}

fn draw_software_card(pixels: &mut [u8], width: usize, height: usize, card: &CardInstance) {
    let x0 = card.bounds[0];
    let y0 = card.bounds[1];
    let card_width = card.bounds[2];
    let card_height = card.bounds[3];
    if card_width <= 0.0 || card_height <= 0.0 {
        return;
    }
    let min_x = x0.floor().max(0.0) as i32;
    let min_y = y0.floor().max(0.0) as i32;
    let max_x = (x0 + card_width).ceil().min(width as f32) as i32;
    let max_y = (y0 + card_height).ceil().min(height as f32) as i32;
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let fill = rgba_f32_to_bgra_u8(card.fill_color);
    let border = rgba_f32_to_bgra_u8(card.border_color);
    let strip = rgba_f32_to_bgra_u8(card.strip_color);
    let radius = card.params[0]
        .min(card_width * 0.5)
        .min(card_height * 0.5)
        .max(0.0);
    let border_width = card.params[1].max(0.0);
    let strip_height = card.params[3].max(0.0);
    let half_w = card_width * 0.5;
    let half_h = card_height * 0.5;
    let center_x = x0 + half_w;
    let center_y = y0 + half_h;
    let inner_x = (half_w - radius).max(0.0);
    let inner_y = (half_h - radius).max(0.0);

    let fast_opaque_fill = fill[3] == 255 && border[3] == 0 && strip[3] == 0;
    let inner_top = (y0 + radius + border_width + strip_height).ceil() as i32;
    let inner_bottom = (y0 + card_height - radius - border_width).floor() as i32;
    let inner_left = (x0 + border_width).ceil().max(0.0) as i32;
    let inner_right = (x0 + card_width - border_width).floor().min(width as f32) as i32;

    for py in min_y..max_y {
        if fast_opaque_fill && py >= inner_top && py < inner_bottom && inner_left < inner_right {
            let row_offset = py as usize * width;
            let start = (row_offset + inner_left as usize) * 4;
            let end = (row_offset + inner_right as usize) * 4;
            if let Some(slice) = pixels.get_mut(start..end) {
                for chunk in slice.as_chunks_mut::<4>().0 {
                    chunk.copy_from_slice(&fill);
                }
            }
            continue;
        }
        let fy = py as f32 + 0.5;
        let local_y = fy - y0;
        let qy = (fy - center_y).abs() - inner_y;
        for px in min_x..max_x {
            let fx = px as f32 + 0.5;
            let qx = (fx - center_x).abs() - inner_x;
            let outside_x = qx.max(0.0);
            let outside_y = qy.max(0.0);
            let sdf = (outside_x * outside_x + outside_y * outside_y).sqrt() + qx.max(qy).min(0.0)
                - radius;
            let coverage = (0.5 - sdf).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let pixel_color = if border_width > 0.0 && border[3] > 0 && sdf > -border_width {
                border
            } else if strip_height > 0.0 && strip[3] > 0 && local_y <= strip_height {
                strip
            } else {
                fill
            };
            blend_pixel(pixels, width, px, py, height, pixel_color, coverage);
        }
    }
}

fn draw_software_circle(pixels: &mut [u8], width: usize, height: usize, circle: &CircleInstance) {
    let cx = circle.center_and_radius[0];
    let cy = circle.center_and_radius[1];
    let radius = circle.center_and_radius[2];
    let border_width = circle.center_and_radius[3];
    if radius <= 0.0 {
        return;
    }
    let fill = rgba_f32_to_bgra_u8(circle.fill_color);
    let border = rgba_f32_to_bgra_u8(circle.border_color);
    let min_x = (cx - radius - 1.0).floor().max(0.0) as i32;
    let min_y = (cy - radius - 1.0).floor().max(0.0) as i32;
    let max_x = (cx + radius + 1.0).ceil().min(width as f32) as i32;
    let max_y = (cy + radius + 1.0).ceil().min(height as f32) as i32;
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
                border
            } else {
                fill
            };
            blend_pixel(pixels, width, px, py, height, pixel_color, coverage);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn wgpu_canvas_renders_four_passes_offscreen() {
        let Some(mut renderer) = WgpuCanvasRenderer::try_new(true) else {
            return;
        };
        let uniforms = CanvasUniforms {
            viewport_size: [2049.0, 64.0],
            camera_origin: [0.0, 0.0],
            zoom: 1.0,
            grid_spacing: 24.0,
            grid_radius: 1.5,
            show_grid: 1,
            background_color: [0.1, 0.1, 0.12, 1.0],
            grid_color: [0.3, 0.3, 0.35, 1.0],
        };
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
        let rendered = renderer.render(&WgpuCanvasFrameInput {
            width: 2049,
            height: 64,
            uniforms,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        assert!(rendered.is_some());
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
        };
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 8,
            height: 8,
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
        };
        let image = render_software_canvas(&WgpuCanvasFrameInput {
            width: 2,
            height: 2,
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
    fn software_canvas_renders_four_passes() {
        let uniforms = CanvasUniforms {
            viewport_size: [256.0, 192.0],
            camera_origin: [0.0, 0.0],
            zoom: 0.5,
            grid_spacing: 24.0,
            grid_radius: 1.0,
            show_grid: 1,
            background_color: [0.1, 0.1, 0.12, 1.0],
            grid_color: [0.3, 0.3, 0.35, 1.0],
        };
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
            uniforms,
            edges: &edges,
            cards: &cards,
            circles: &circles,
        });
        assert!(image.is_some());
    }
}
