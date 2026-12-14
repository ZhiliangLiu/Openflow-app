use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::{Arc, Mutex};

use types::CancellationToken;

use crate::error::{SceneError, SceneErrorCode};
use crate::frame::{OrbitCamera, PreviewSize};
use crate::math::Vec3;
use crate::physics::{PoseScene, build_subject_capsules};
use crate::pose_renderer::PoseRenderChannel;

const ROW_ALIGNMENT: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
const VERTEX_STRIDE: u64 = 36;
const UNIFORM_BYTES: usize = 144;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MeshVertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
}

impl MeshVertex {
    fn new(position: Vec3, normal: Vec3, color: [f32; 3]) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.normalize_or(Vec3::UNIT_Y).to_array(),
            color,
        }
    }

    fn write_bytes(&self, out: &mut Vec<u8>) {
        for value in self.position {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.normal {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.color {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
}

#[derive(Debug)]
pub(crate) struct WgpuPoseBackend {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    backend_name: String,
}

impl WgpuPoseBackend {
    pub(crate) async fn try_new() -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
        {
            Ok(adapter) => adapter,
            Err(_) => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                    apply_limit_buckets: false,
                })
                .await
                .ok()?,
        };
        let info = adapter.get_info();
        let backend_name = format!("{:?}:{}", info.backend, info.name);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("openflow-pose-studio-device"),
                ..wgpu::DeviceDescriptor::default()
            })
            .await
            .ok()?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pose-mesh-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../assets/pose_mesh.wgsl").into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pose-camera-bgl"),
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
            label: Some("pose-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let vertex_attributes = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 24,
                shader_location: 2,
            },
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pose-mesh-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_STRIDE,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertex_attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Some(Self {
            device,
            queue,
            pipeline,
            bind_group_layout,
            backend_name,
        })
    }

    pub(crate) fn backend_name(&self) -> &str {
        &self.backend_name
    }

    pub(crate) fn render_rgba8(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
        channel: PoseRenderChannel,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, SceneError> {
        if cancel.is_cancelled() {
            return Err(SceneError::new(
                SceneErrorCode::Cancelled,
                "wgpu pose render cancelled",
            ));
        }
        let camera = camera.validate()?;
        let width = size.width();
        let height = size.height();
        let max_dimension = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max_dimension || height > max_dimension {
            return Err(SceneError::new(
                SceneErrorCode::InvalidSize,
                format!(
                    "preview dimensions {width}x{height} exceed wgpu texture limit 1..={max_dimension}"
                ),
            ));
        }
        let (vertices, indices) = build_scene_mesh(scene, channel);
        let mut vertex_bytes = Vec::with_capacity(vertices.len() * (VERTEX_STRIDE as usize));
        for vertex in &vertices {
            vertex.write_bytes(&mut vertex_bytes);
        }
        let mut index_bytes = Vec::with_capacity(indices.len() * 4);
        for index in &indices {
            index_bytes.extend_from_slice(&index.to_le_bytes());
        }
        let uniform_bytes = build_camera_uniform(camera, width, height, channel);

        let uniform_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pose-camera-uniform"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&uniform_buffer, 0, &uniform_bytes);

        let vertex_buffer_size = (vertex_bytes.len().max(VERTEX_STRIDE as usize)) as u64;
        let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pose-vertex-buffer"),
            size: vertex_buffer_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !vertex_bytes.is_empty() {
            self.queue.write_buffer(&vertex_buffer, 0, &vertex_bytes);
        }

        let index_buffer_size = (index_bytes.len().max(4)) as u64;
        let index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pose-index-buffer"),
            size: index_buffer_size,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !index_bytes.is_empty() {
            self.queue.write_buffer(&index_buffer, 0, &index_bytes);
        }

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pose-camera-bg"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pose-color-target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pose-depth-target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = aligned_bytes_per_row(width)?;
        let staging_size = u64::from(bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or_else(|| {
                SceneError::new(SceneErrorCode::InvalidSize, "staging buffer size overflow")
            })?;
        let staging_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pose-readback-staging"),
            size: staging_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let clear_color = match channel {
            PoseRenderChannel::Mannequin => wgpu::Color {
                r: 236.0 / 255.0,
                g: 239.0 / 255.0,
                b: 244.0 / 255.0,
                a: 1.0,
            },
            PoseRenderChannel::Depth | PoseRenderChannel::OpenPose => wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pose-render-encoder"),
            });
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pose-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !indices.is_empty() {
                render_pass.set_pipeline(&self.pipeline);
                render_pass.set_bind_group(0, &bind_group, &[]);
                render_pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                render_pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..(indices.len() as u32), 0, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        if cancel.is_cancelled() {
            return Err(SceneError::new(
                SceneErrorCode::Cancelled,
                "wgpu pose render cancelled before submit",
            ));
        }
        let submission = self.queue.submit(std::iter::once(encoder.finish()));

        let slice = staging_buffer.slice(..);
        let map_result = Arc::new(Mutex::new(None));
        let map_result_callback = Arc::clone(&map_result);
        slice.map_async(wgpu::MapMode::Read, move |status| {
            let mut slot = map_result_callback
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *slot = Some(status);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|_| {
                SceneError::new(
                    SceneErrorCode::ReadbackFailed,
                    "wgpu device poll failed during readback",
                )
            })?;
        let status = {
            let mut slot = map_result.lock().map_err(|_| {
                SceneError::new(
                    SceneErrorCode::ReadbackFailed,
                    "wgpu staging buffer map state is poisoned",
                )
            })?;
            slot.take().ok_or_else(|| {
                SceneError::new(
                    SceneErrorCode::ReadbackFailed,
                    "wgpu staging buffer map did not complete",
                )
            })?
        };
        if status.is_err() {
            return Err(SceneError::new(
                SceneErrorCode::ReadbackFailed,
                "wgpu staging buffer map failed",
            ));
        }
        let mapped = slice.get_mapped_range().map_err(|_| {
            SceneError::new(
                SceneErrorCode::ReadbackFailed,
                "wgpu staging buffer range is not mapped",
            )
        })?;
        let rgba = strip_row_padding(&mapped, width, height, bytes_per_row);
        drop(mapped);
        staging_buffer.unmap();
        rgba
    }
}

pub(crate) fn aligned_bytes_per_row(width: u32) -> Result<u32, SceneError> {
    let unaligned = width
        .checked_mul(4)
        .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "row byte stride overflow"))?;
    let remainder = unaligned % ROW_ALIGNMENT;
    if remainder == 0 {
        Ok(unaligned)
    } else {
        unaligned
            .checked_add(ROW_ALIGNMENT - remainder)
            .ok_or_else(|| {
                SceneError::new(SceneErrorCode::InvalidSize, "aligned row stride overflow")
            })
    }
}

pub(crate) fn strip_row_padding(
    padded: &[u8],
    width: u32,
    height: u32,
    bytes_per_row: u32,
) -> Result<Vec<u8>, SceneError> {
    let row_bytes = (width as usize).checked_mul(4).ok_or_else(|| {
        SceneError::new(SceneErrorCode::InvalidSize, "unpadded row byte overflow")
    })?;
    let stride = bytes_per_row as usize;
    if stride < row_bytes {
        return Err(SceneError::new(
            SceneErrorCode::ReadbackFailed,
            "padded stride smaller than row width",
        ));
    }
    let required = stride.checked_mul(height as usize).ok_or_else(|| {
        SceneError::new(SceneErrorCode::InvalidSize, "padded buffer size overflow")
    })?;
    if padded.len() < required {
        return Err(SceneError::new(
            SceneErrorCode::ReadbackFailed,
            "mapped readback buffer smaller than expected",
        ));
    }
    let mut tight = Vec::with_capacity(row_bytes * (height as usize));
    for row in 0..(height as usize) {
        let start = row * stride;
        let end = start + row_bytes;
        tight.extend_from_slice(&padded[start..end]);
    }
    Ok(tight)
}

pub(crate) fn build_scene_mesh(
    scene: &PoseScene,
    channel: PoseRenderChannel,
) -> (Vec<MeshVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    if channel == PoseRenderChannel::Mannequin {
        append_ground_grid(&mut vertices, &mut indices);
    }
    for prop in &scene.props {
        let color = [
            prop.color_rgb[0] as f32 / 255.0,
            prop.color_rgb[1] as f32 / 255.0,
            prop.color_rgb[2] as f32 / 255.0,
        ];
        append_box_mesh(
            &mut vertices,
            &mut indices,
            prop.center,
            Vec3::new(
                prop.half_extents.x.abs(),
                prop.half_extents.y.abs(),
                prop.half_extents.z.abs(),
            ),
            color,
        );
    }
    for (subject_index, subject) in scene.subjects.iter().enumerate() {
        let color = [
            subject.color_rgb[0] as f32 / 255.0,
            subject.color_rgb[1] as f32 / 255.0,
            subject.color_rgb[2] as f32 / 255.0,
        ];
        for capsule in build_subject_capsules(subject_index, subject.proportions) {
            let start = subject.joint_position(capsule.start_joint);
            let end = subject.joint_position(capsule.end_joint);
            append_capsule_mesh(
                &mut vertices,
                &mut indices,
                start,
                end,
                capsule.radius,
                color,
            );
        }
    }
    (vertices, indices)
}

fn append_ground_grid(vertices: &mut Vec<MeshVertex>, indices: &mut Vec<u32>) {
    let color = [212.0 / 255.0, 218.0 / 255.0, 226.0 / 255.0];
    let half_thickness = 0.004f32;
    let y = 0.001f32;
    for step in -4..=4 {
        let coord = step as f32 * 0.5;
        append_quad(
            vertices,
            indices,
            Vec3::new(coord - half_thickness, y, -2.0),
            Vec3::new(coord + half_thickness, y, -2.0),
            Vec3::new(coord + half_thickness, y, 2.0),
            Vec3::new(coord - half_thickness, y, 2.0),
            Vec3::UNIT_Y,
            color,
        );
        append_quad(
            vertices,
            indices,
            Vec3::new(-2.0, y, coord - half_thickness),
            Vec3::new(2.0, y, coord - half_thickness),
            Vec3::new(2.0, y, coord + half_thickness),
            Vec3::new(-2.0, y, coord + half_thickness),
            Vec3::UNIT_Y,
            color,
        );
    }
}

fn append_box_mesh(
    vertices: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    half: Vec3,
    color: [f32; 3],
) {
    let min = center - half;
    let max = center + half;
    let faces = [
        (
            Vec3::new(0.0, 0.0, 1.0),
            [
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(min.x, max.y, max.z),
            ],
        ),
        (
            Vec3::new(0.0, 0.0, -1.0),
            [
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(max.x, max.y, min.z),
            ],
        ),
        (
            Vec3::new(1.0, 0.0, 0.0),
            [
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(max.x, max.y, max.z),
            ],
        ),
        (
            Vec3::new(-1.0, 0.0, 0.0),
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(min.x, max.y, min.z),
            ],
        ),
        (
            Vec3::new(0.0, 1.0, 0.0),
            [
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(min.x, max.y, min.z),
            ],
        ),
        (
            Vec3::new(0.0, -1.0, 0.0),
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(min.x, min.y, max.z),
            ],
        ),
    ];
    for (normal, corners) in faces {
        append_quad(
            vertices, indices, corners[0], corners[1], corners[2], corners[3], normal, color,
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "quad helper appends four vertices and two triangles directly into mesh buffers"
)]
fn append_quad(
    vertices: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    d: Vec3,
    normal: Vec3,
    color: [f32; 3],
) {
    let base = vertices.len() as u32;
    vertices.push(MeshVertex::new(a, normal, color));
    vertices.push(MeshVertex::new(b, normal, color));
    vertices.push(MeshVertex::new(c, normal, color));
    vertices.push(MeshVertex::new(d, normal, color));
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn append_capsule_mesh(
    vertices: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    start: Vec3,
    end: Vec3,
    radius: f32,
    color: [f32; 3],
) {
    let axis = end - start;
    let length = axis.length();
    let up = if length > 1.0e-5 {
        axis * (1.0 / length)
    } else {
        Vec3::UNIT_Y
    };
    let reference = if up.y.abs() < 0.9 {
        Vec3::UNIT_Y
    } else {
        Vec3::UNIT_X
    };
    let right = reference.cross(up).normalize_or(Vec3::UNIT_X);
    let forward = up.cross(right).normalize_or(Vec3::UNIT_Z);

    const SEGMENTS: usize = 12;
    const CAP_RINGS: usize = 4;
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(CAP_RINGS * 2 + 2);

    for ring in 0..=CAP_RINGS {
        let phi = -FRAC_PI_2 + (ring as f32 / CAP_RINGS as f32) * FRAC_PI_2;
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();
        let ring_color = [color[0] * 0.92, color[1] * 0.92, color[2] * 0.92];
        rings.push(push_ring(
            vertices, start, right, forward, up, radius, cos_phi, sin_phi, SEGMENTS, ring_color,
        ));
    }
    for ring in 0..=CAP_RINGS {
        let phi = (ring as f32 / CAP_RINGS as f32) * FRAC_PI_2;
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();
        let ring_color = if ring == 0 {
            color
        } else {
            [color[0] * 0.92, color[1] * 0.92, color[2] * 0.92]
        };
        rings.push(push_ring(
            vertices, end, right, forward, up, radius, cos_phi, sin_phi, SEGMENTS, ring_color,
        ));
    }

    for pair in rings.windows(2) {
        let lower = &pair[0];
        let upper = &pair[1];
        for segment in 0..SEGMENTS {
            let next = (segment + 1) % SEGMENTS;
            let a = lower[segment];
            let b = lower[next];
            let c = upper[next];
            let d = upper[segment];
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "ring builder projects radial capsule vertices using precomputed local basis vectors"
)]
fn push_ring(
    vertices: &mut Vec<MeshVertex>,
    center: Vec3,
    right: Vec3,
    forward: Vec3,
    up: Vec3,
    radius: f32,
    cos_phi: f32,
    sin_phi: f32,
    segments: usize,
    color: [f32; 3],
) -> Vec<u32> {
    let mut ring_indices = Vec::with_capacity(segments);
    for segment in 0..segments {
        let theta = (segment as f32 / segments as f32) * TAU;
        let radial = right * theta.cos() + forward * theta.sin();
        let normal = (radial * cos_phi + up * sin_phi).normalize_or(up);
        let position = center + normal * radius;
        ring_indices.push(vertices.len() as u32);
        vertices.push(MeshVertex::new(position, normal, color));
    }
    ring_indices
}

fn build_camera_uniform(
    camera: OrbitCamera,
    width: u32,
    height: u32,
    channel: PoseRenderChannel,
) -> [u8; UNIFORM_BYTES] {
    let eye = camera.position();
    let (right, up, forward) = camera.basis();
    let raw_fov = camera.fov_degrees();
    let fov_radians = if raw_fov.is_finite() {
        raw_fov.to_radians().clamp(0.1, PI - 0.1)
    } else {
        42.0_f32.to_radians()
    };
    let aspect = (width as f32) / (height.max(1) as f32);
    let f = 1.0 / (fov_radians * 0.5).tan();
    let near = 0.08f32;
    let far = 50.0f32;

    let view = [
        [right.x, up.x, -forward.x, 0.0],
        [right.y, up.y, -forward.y, 0.0],
        [right.z, up.z, -forward.z, 0.0],
        [-right.dot(eye), -up.dot(eye), forward.dot(eye), 1.0],
    ];
    let proj = [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, (near * far) / (near - far), 0.0],
    ];
    let view_proj = mul_mat4(proj, view);
    let light_key = Vec3::new(0.45, 0.78, 0.42).normalize_or(Vec3::UNIT_Y);
    let light_rim = Vec3::new(-0.55, 0.40, -0.72).normalize_or(Vec3::UNIT_Y);
    let mode_x = if channel == PoseRenderChannel::Depth {
        1.0f32
    } else {
        0.0f32
    };

    let mut bytes = [0u8; UNIFORM_BYTES];
    let mut offset = 0usize;
    for column in view_proj {
        for value in column {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            offset += 4;
        }
    }
    let vectors = [
        [eye.x, eye.y, eye.z, 1.0],
        [forward.x, forward.y, forward.z, 0.0],
        [light_key.x, light_key.y, light_key.z, 0.0],
        [light_rim.x, light_rim.y, light_rim.z, 0.0],
        [mode_x, 0.0, 0.0, 0.0],
    ];
    for vector in vectors {
        for value in vector {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            offset += 4;
        }
    }
    bytes
}

fn mul_mat4(left: [[f32; 4]; 4], right: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            out[col][row] = left[0][row] * right[col][0]
                + left[1][row] * right[col][1]
                + left[2][row] * right[col][2]
                + left[3][row] * right[col][3];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use types::CancellationToken;

    use crate::frame::{OrbitCamera, PreviewSize};
    use crate::physics::{PosePreset, PoseScene};
    use crate::pose_renderer::PoseRenderChannel;

    use super::{WgpuPoseBackend, aligned_bytes_per_row, build_scene_mesh, strip_row_padding};

    #[test]
    fn strip_row_padding_handles_unaligned_65px_width() {
        let width = 65u32;
        let height = 4u32;
        let stride = aligned_bytes_per_row(width).expect("aligned stride");
        assert_eq!(stride, 512);
        let mut padded = vec![0u8; (stride * height) as usize];
        for row in 0..height {
            for col in 0..width {
                let offset = (row * stride + col * 4) as usize;
                padded[offset] = col as u8;
                padded[offset + 1] = row as u8;
                padded[offset + 2] = 200;
                padded[offset + 3] = 255;
            }
        }
        let tight = strip_row_padding(&padded, width, height, stride).expect("strip padding");
        assert_eq!(tight.len(), (width * height * 4) as usize);
        assert_eq!(&tight[0..4], &[0, 0, 200, 255]);
        let last_row_start = ((height - 1) * width * 4) as usize;
        assert_eq!(
            &tight[last_row_start..last_row_start + 4],
            &[0, (height - 1) as u8, 200, 255]
        );
    }

    #[test]
    fn build_scene_mesh_generates_valid_indexed_triangles() {
        let scene = PoseScene::from_preset(PosePreset::SingleSitting);
        let (vertices, indices) = build_scene_mesh(&scene, PoseRenderChannel::Mannequin);
        assert!(!vertices.is_empty());
        assert!(!indices.is_empty());
        assert_eq!(indices.len() % 3, 0);
        for &index in &indices {
            assert!((index as usize) < vertices.len());
        }
    }

    #[tokio::test]
    #[ignore]
    async fn gpu_render_pose_scene() {
        let Some(backend) = WgpuPoseBackend::try_new().await else {
            return;
        };
        assert!(!backend.backend_name().is_empty());
        let scene = PoseScene::dual_default();
        let size = PreviewSize::new(160, 120).expect("size");
        let rgba = backend
            .render_rgba8(
                &scene,
                OrbitCamera::default(),
                size,
                PoseRenderChannel::Mannequin,
                &CancellationToken::new(),
            )
            .expect("wgpu mannequin render");
        assert_eq!(rgba.len(), 160 * 120 * 4);
        assert!(rgba.chunks(4).any(|pixel| pixel != [236, 239, 244, 255]));

        let depth_rgba = backend
            .render_rgba8(
                &scene,
                OrbitCamera::default(),
                size,
                PoseRenderChannel::Depth,
                &CancellationToken::new(),
            )
            .expect("wgpu depth render");
        assert_eq!(depth_rgba.len(), 160 * 120 * 4);
        assert!(depth_rgba.chunks(4).any(|pixel| pixel[0] > 0));
        assert!(
            depth_rgba
                .chunks(4)
                .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2] && pixel[3] == 255)
        );
    }
}
