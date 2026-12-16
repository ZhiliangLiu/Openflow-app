use std::io::Cursor;

use image::{ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use types::CancellationToken;

use crate::error::{SceneError, SceneErrorCode};
use crate::frame::{OrbitCamera, PreviewFrame, PreviewQuality, PreviewSize, SceneContext};
use crate::math::{Vec2, Vec3};
use crate::physics::{
    CapsuleSegment, PoseScene, PoseSubject, SkeletonJoint, build_subject_capsules,
};

const MAX_REFERENCE_SHEET_PIXELS: usize = 8_294_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PoseRenderBackend {
    Wgpu,
    #[default]
    CpuFallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PoseRenderChannel {
    #[default]
    Mannequin,
    Depth,
    OpenPose,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProjectedJoint {
    pub subject_id: String,
    pub subject_index: usize,
    pub joint: SkeletonJoint,
    pub screen_position: Vec2,
    pub depth: f32,
    pub visible: bool,
}

impl Default for ProjectedJoint {
    fn default() -> Self {
        Self {
            subject_id: String::from("subject_1"),
            subject_index: 0,
            joint: SkeletonJoint::Pelvis,
            screen_position: Vec2::ZERO,
            depth: 0.0,
            visible: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProjectedGizmoAxes {
    pub origin: Vec2,
    pub axis_x_end: Vec2,
    pub axis_y_end: Vec2,
    pub axis_z_end: Vec2,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PoseInteractionProjection {
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub joints: Vec<ProjectedJoint>,
}

impl PoseInteractionProjection {
    pub fn pick_joint(&self, cursor: Vec2, max_radius_pixels: f32) -> Option<&ProjectedJoint> {
        if !cursor.x.is_finite()
            || !cursor.y.is_finite()
            || !max_radius_pixels.is_finite()
            || max_radius_pixels < 0.0
        {
            return None;
        }
        let mut best: Option<(&ProjectedJoint, f32)> = None;
        for joint in &self.joints {
            if !joint.visible {
                continue;
            }
            let distance = joint.screen_position.distance(cursor);
            if !distance.is_finite() || distance > max_radius_pixels {
                continue;
            }
            let replace = match best {
                None => true,
                Some((current_best, best_distance)) => {
                    distance < best_distance - 2.0
                        || ((distance - best_distance).abs() <= 2.0
                            && joint.depth < current_best.depth)
                }
            };
            if replace {
                best = Some((joint, distance));
            }
        }
        best.map(|(joint, _)| joint)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HorizontalPlacement {
    Left,
    Center,
    Right,
}

impl HorizontalPlacement {
    pub const fn as_en(self) -> &'static str {
        match self {
            Self::Left => "on the left",
            Self::Center => "in the center",
            Self::Right => "on the right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DepthPlacement {
    Foreground,
    Midground,
    Background,
}

impl DepthPlacement {
    pub const fn as_en(self) -> &'static str {
        match self {
            Self::Foreground => "in the foreground",
            Self::Midground => "in the midground",
            Self::Background => "in the background",
        }
    }
}

impl Default for PoseSubjectMapping {
    fn default() -> Self {
        Self {
            badge_number: 1,
            subject_id: String::from("subject_1"),
            label: String::from("Character 1"),
            entity_reference: None,
            color_name: String::from("blue"),
            color_rgb: [74, 144, 217],
            horizontal: HorizontalPlacement::Center,
            depth: DepthPlacement::Midground,
            screen_center_x: 0.0,
            camera_depth: 0.0,
            reference_image_slot: 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PoseSubjectMapping {
    pub badge_number: usize,
    pub subject_id: String,
    pub label: String,
    pub entity_reference: Option<String>,
    pub color_name: String,
    pub color_rgb: [u8; 3],
    pub horizontal: HorizontalPlacement,
    pub depth: DepthPlacement,
    pub screen_center_x: f32,
    pub camera_depth: f32,
    pub reference_image_slot: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CompiledPosePrompt {
    pub prompt: String,
    pub mappings: Vec<PoseSubjectMapping>,
    pub required_reference_images: usize,
    pub requires_composite_sheet_for_two_slot_models: bool,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PoseExportBundle {
    pub mannequin_png: Vec<u8>,
    pub depth_png: Vec<u8>,
    pub openpose_png: Vec<u8>,
    pub compiled_prompt: CompiledPosePrompt,
    pub projection: PoseInteractionProjection,
}

#[derive(Clone, Debug)]
pub struct PoseRenderer {
    context: SceneContext,
}

impl PoseRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError> {
        Ok(Self::from_context(context.clone()))
    }

    pub fn from_context(context: SceneContext) -> Self {
        Self { context }
    }

    pub fn active_backend(&self) -> PoseRenderBackend {
        if self.context.has_wgpu_backend() {
            PoseRenderBackend::Wgpu
        } else {
            PoseRenderBackend::CpuFallback
        }
    }

    pub fn backend_name(&self) -> Option<&str> {
        self.context.wgpu_backend_name()
    }

    pub fn project_interaction(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
    ) -> Result<PoseInteractionProjection, SceneError> {
        scene.validate()?;
        let camera = camera.validate()?;
        let camera_view = CameraProjection::new(camera, size.width(), size.height());
        let mut joints = Vec::with_capacity(scene.subjects.len() * SkeletonJoint::ALL.len());
        for (subject_index, subject) in scene.subjects.iter().enumerate() {
            for joint in SkeletonJoint::ALL {
                let world_position = subject.joint_position(joint);
                let (screen_position, depth, visible) = camera_view.project_point(world_position);
                joints.push(ProjectedJoint {
                    subject_id: subject.subject_id.clone(),
                    subject_index,
                    joint,
                    screen_position,
                    depth,
                    visible,
                });
            }
        }
        Ok(PoseInteractionProjection {
            viewport_width: size.width(),
            viewport_height: size.height(),
            joints,
        })
    }

    pub fn project_gizmo_axes(
        &self,
        origin_world: Vec3,
        camera: OrbitCamera,
        size: PreviewSize,
        axis_length: f32,
    ) -> Option<ProjectedGizmoAxes> {
        let camera = camera.validate().ok()?;
        let camera_view = CameraProjection::new(camera, size.width(), size.height());
        let (origin, _, visible) = camera_view.project_point(origin_world);
        if !visible {
            return None;
        }
        let (axis_x_end, _, _) =
            camera_view.project_point(origin_world + Vec3::UNIT_X * axis_length);
        let (axis_y_end, _, _) =
            camera_view.project_point(origin_world + Vec3::UNIT_Y * axis_length);
        let (axis_z_end, _, _) =
            camera_view.project_point(origin_world + Vec3::UNIT_Z * axis_length);
        Some(ProjectedGizmoAxes {
            origin,
            axis_x_end,
            axis_y_end,
            axis_z_end,
        })
    }

    pub async fn render(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
        quality: PreviewQuality,
        channel: PoseRenderChannel,
        cancel: CancellationToken,
    ) -> Result<(PreviewFrame, PoseInteractionProjection), SceneError> {
        scene.validate()?;
        let camera = camera.validate()?;
        if cancel.is_cancelled() {
            return Err(SceneError::new(
                SceneErrorCode::Cancelled,
                "pose preview render cancelled",
            ));
        }

        let effective_size = match quality {
            PreviewQuality::Interactive => size.scaled(0.65)?,
            PreviewQuality::Final => size,
        };
        let byte_len = effective_size.byte_len()?;
        let _lease = self.context.acquire_readback_slot(byte_len)?;

        let projection = self.project_interaction(scene, camera, size)?;
        let wgpu_backend = if channel == PoseRenderChannel::OpenPose {
            None
        } else {
            self.context.wgpu_backend().await
        };
        let scene_clone = scene.clone();
        let cancel_clone = cancel.clone();
        let rgba8 = tokio::task::spawn_blocking(move || {
            if let Some(backend) = wgpu_backend {
                match backend.render_rgba8(
                    &scene_clone,
                    camera,
                    effective_size,
                    channel,
                    &cancel_clone,
                ) {
                    Ok(mut gpu_rgba) => {
                        if channel == PoseRenderChannel::Mannequin {
                            let badge_projection = CameraProjection::new(
                                camera,
                                effective_size.width(),
                                effective_size.height(),
                            );
                            overlay_identity_badges(
                                &mut gpu_rgba,
                                effective_size.width(),
                                effective_size.height(),
                                &scene_clone,
                                &badge_projection,
                            );
                        }
                        return Ok(gpu_rgba);
                    }
                    Err(error) if error.code() == SceneErrorCode::Cancelled => {
                        return Err(error);
                    }
                    Err(_) => {}
                }
            }
            rasterize_pose_scene(&scene_clone, camera, effective_size, channel, &cancel_clone)
        })
        .await
        .map_err(|error| {
            SceneError::new(
                SceneErrorCode::ReadbackFailed,
                format!("pose render worker failed: {error}"),
            )
        })??;

        let frame = PreviewFrame::from_rgba8(effective_size, rgba8)?;
        Ok((frame, projection))
    }

    pub async fn export_bundle(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
        use_composite_sheet_prompt: bool,
        cancel: CancellationToken,
    ) -> Result<PoseExportBundle, SceneError> {
        self.export_bundle_with_slots(
            scene,
            camera,
            size,
            use_composite_sheet_prompt,
            false,
            cancel,
        )
        .await
    }

    pub async fn export_bundle_with_slots(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
        use_composite_sheet_prompt: bool,
        include_depth_map: bool,
        cancel: CancellationToken,
    ) -> Result<PoseExportBundle, SceneError> {
        let (mannequin_frame, projection) = self
            .render(
                scene,
                camera,
                size,
                PreviewQuality::Final,
                PoseRenderChannel::Mannequin,
                cancel.clone(),
            )
            .await?;
        let (depth_frame, _) = self
            .render(
                scene,
                camera,
                size,
                PreviewQuality::Final,
                PoseRenderChannel::Depth,
                cancel.clone(),
            )
            .await?;
        let (openpose_frame, _) = self
            .render(
                scene,
                camera,
                size,
                PreviewQuality::Final,
                PoseRenderChannel::OpenPose,
                cancel,
            )
            .await?;

        let mannequin_png = encode_frame_png(&mannequin_frame)?;
        let depth_png = encode_frame_png(&depth_frame)?;
        let openpose_png = encode_frame_png(&openpose_frame)?;
        let compiled_prompt = build_pose_prompt_with_slots(
            scene,
            camera,
            use_composite_sheet_prompt,
            include_depth_map,
        )?;

        Ok(PoseExportBundle {
            mannequin_png,
            depth_png,
            openpose_png,
            compiled_prompt,
            projection,
        })
    }
}

pub fn encode_frame_png(frame: &PreviewFrame) -> Result<Vec<u8>, SceneError> {
    let image = RgbaImage::from_raw(
        frame.size().width(),
        frame.size().height(),
        frame.rgba8().to_vec(),
    )
    .ok_or_else(|| {
        SceneError::new(
            SceneErrorCode::ReadbackFailed,
            "failed to build RGBA image from preview frame",
        )
    })?;
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, ImageFormat::Png)
        .map_err(|error| {
            SceneError::new(
                SceneErrorCode::ReadbackFailed,
                format!("failed to encode PNG: {error}"),
            )
        })?;
    Ok(buffer.into_inner())
}

pub fn build_pose_prompt(
    scene: &PoseScene,
    camera: OrbitCamera,
    use_composite_sheet: bool,
) -> Result<CompiledPosePrompt, SceneError> {
    build_pose_prompt_with_slots(scene, camera, use_composite_sheet, false)
}

pub fn build_pose_prompt_with_slots(
    scene: &PoseScene,
    camera: OrbitCamera,
    use_composite_sheet: bool,
    include_depth_map: bool,
) -> Result<CompiledPosePrompt, SceneError> {
    scene.validate()?;
    let camera = camera.validate()?;
    let projection = CameraProjection::new(camera, 1000, 1000);
    let mut entries = Vec::with_capacity(scene.subjects.len());
    for (index, subject) in scene.subjects.iter().enumerate() {
        let pelvis = subject.joint_position(SkeletonJoint::Pelvis);
        let (screen_pos, depth, _) = projection.project_point(pelvis);
        entries.push((index, subject, screen_pos.x, depth));
    }

    let mut sorted_by_x = entries.clone();
    sorted_by_x.sort_by(|left, right| left.2.total_cmp(&right.2));
    let mut sorted_by_depth = entries.clone();
    sorted_by_depth.sort_by(|left, right| left.3.total_cmp(&right.3));

    let count = scene.subjects.len();
    let effective_sheet = use_composite_sheet && count > 1;
    let effective_depth = include_depth_map && !effective_sheet;
    let reference_start_slot = if effective_depth { 3 } else { 2 };
    let mut unique_reference_slots: Vec<(String, usize)> = Vec::new();
    let mut next_reference_slot = reference_start_slot;
    let mut mappings = Vec::with_capacity(count);
    for (index, subject, screen_x, depth) in entries {
        let x_rank = sorted_by_x
            .iter()
            .position(|candidate| candidate.0 == index)
            .unwrap_or(0);
        let depth_rank = sorted_by_depth
            .iter()
            .position(|candidate| candidate.0 == index)
            .unwrap_or(0);

        let horizontal = if count == 1 {
            HorizontalPlacement::Center
        } else if count == 2 {
            if x_rank == 0 {
                HorizontalPlacement::Left
            } else {
                HorizontalPlacement::Right
            }
        } else if x_rank == 0 {
            HorizontalPlacement::Left
        } else if x_rank + 1 == count {
            HorizontalPlacement::Right
        } else {
            HorizontalPlacement::Center
        };

        let depth_placement = if count == 1 {
            DepthPlacement::Midground
        } else if depth_rank == 0 {
            DepthPlacement::Foreground
        } else if depth_rank + 1 == count {
            DepthPlacement::Background
        } else {
            DepthPlacement::Midground
        };

        let reference_image_slot = if effective_sheet {
            reference_start_slot
        } else if let Some(normalized) = subject
            .entity_reference
            .as_deref()
            .map(normalize_entity_reference)
            .filter(|value| !value.is_empty())
        {
            if let Some((_, existing_slot)) = unique_reference_slots
                .iter()
                .find(|(key, _)| key == &normalized)
            {
                *existing_slot
            } else {
                let assigned = next_reference_slot;
                unique_reference_slots.push((normalized, assigned));
                next_reference_slot += 1;
                assigned
            }
        } else {
            let assigned = next_reference_slot;
            next_reference_slot += 1;
            assigned
        };
        mappings.push(PoseSubjectMapping {
            badge_number: index + 1,
            subject_id: subject.subject_id.clone(),
            label: subject.label.clone(),
            entity_reference: subject.entity_reference.clone(),
            color_name: subject.color_name.clone(),
            color_rgb: subject.color_rgb,
            horizontal,
            depth: depth_placement,
            screen_center_x: screen_x,
            camera_depth: depth,
            reference_image_slot,
        });
    }

    let mut prompt_lines = Vec::new();
    if count == 1 {
        let mapping = &mappings[0];
        let character_slot = mapping.reference_image_slot;
        let character_clause = match &mapping.entity_reference {
            Some(reference) => format!("the character from Image {character_slot} ({reference})"),
            None => format!(
                "the character from Image {character_slot} ({})",
                mapping.label
            ),
        };
        if effective_depth {
            prompt_lines.push(format!(
                "Replace the {} mannequin in Image 1 (guided by the 3D depth map in Image 2) with {character_clause}. Keep the exact pose, limb placement, depth layering, and camera angle from Image 1 and Image 2, while strictly preserving the character's original face, hairstyle, and clothing from Image {character_slot}.",
                mapping.color_name
            ));
        } else {
            prompt_lines.push(format!(
                "Replace the {} mannequin in Image 1 with {character_clause}. Keep the exact pose, limb placement, and camera angle from Image 1, while strictly preserving the character's original face, hairstyle, and clothing from Image {character_slot}.",
                mapping.color_name
            ));
        }
    } else if effective_sheet {
        prompt_lines.push(String::from(
            "Multi-character pose transfer using Image 1 (3D color-coded and numbered mannequins) and Image 2 (color-framed character reference sheet):",
        ));
        for mapping in &mappings {
            let identity = mapping
                .entity_reference
                .as_deref()
                .unwrap_or(mapping.label.as_str());
            prompt_lines.push(format!(
                "- Mannequin #{} ({} mannequin, {}, {}): replace with panel #{} ({} border, {}) in Image 2; strictly preserve face, hair, and full outfit.",
                mapping.badge_number,
                mapping.color_name,
                mapping.horizontal.as_en(),
                mapping.depth.as_en(),
                mapping.badge_number,
                mapping.color_name,
                identity,
            ));
        }
        prompt_lines.push(String::from(
            "Preserve exact poses, relative heights, physical contact, and framing from Image 1 without swapping identities or outfits.",
        ));
    } else {
        if effective_depth {
            prompt_lines.push(String::from(
                "Multi-character pose transfer using Image 1 (3D color-coded and numbered mannequins) and Image 2 (3D depth map) as pose and depth references:",
            ));
        } else {
            prompt_lines.push(String::from(
                "Multi-character pose transfer using Image 1 as the 3D color-coded and numbered pose reference:",
            ));
        }
        for mapping in &mappings {
            let identity = mapping
                .entity_reference
                .as_deref()
                .unwrap_or(mapping.label.as_str());
            prompt_lines.push(format!(
                "- Mannequin #{} ({} mannequin, {}, {}): replace with the character from Image {} ({}); strictly preserve face, hair, and full outfit.",
                mapping.badge_number,
                mapping.color_name,
                mapping.horizontal.as_en(),
                mapping.depth.as_en(),
                mapping.reference_image_slot,
                identity,
            ));
        }
        prompt_lines.push(String::from(
            "Preserve exact poses, relative heights, physical contact, and camera framing from Image 1 without swapping identities or outfits.",
        ));
    }
    prompt_lines.push(String::from(
        "Remove all mannequin surfaces, joint spheres, color coding, and number badges from the final image.",
    ));

    let required_reference_images = if effective_sheet {
        2
    } else {
        next_reference_slot.saturating_sub(1)
    };
    Ok(CompiledPosePrompt {
        prompt: prompt_lines.join("\n"),
        mappings,
        required_reference_images,
        requires_composite_sheet_for_two_slot_models: count > 1,
    })
}

fn normalize_entity_reference(reference: &str) -> String {
    reference
        .trim()
        .trim_start_matches("@{")
        .trim_end_matches('}')
        .to_owned()
}

pub fn compose_color_coded_reference_sheet(
    panels: &[(&[u8], [u8; 3], usize)],
    panel_width: u32,
    panel_height: u32,
) -> Result<Vec<u8>, SceneError> {
    if panels.is_empty() || panels.len() > crate::physics::MAX_POSE_SUBJECTS {
        return Err(SceneError::new(
            SceneErrorCode::InvalidPose,
            "reference sheet requires between 1 and 4 character panels",
        ));
    }
    if panel_width == 0 || panel_height == 0 {
        return Err(SceneError::new(
            SceneErrorCode::InvalidSize,
            "reference sheet panel dimensions must be non-zero",
        ));
    }
    let border = 14u32;
    let cell_width = panel_width
        .checked_add(border * 2)
        .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "sheet width overflow"))?;
    let total_width = cell_width
        .checked_mul(panels.len() as u32)
        .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "sheet width overflow"))?;
    let total_height = panel_height
        .checked_add(border * 2)
        .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "sheet height overflow"))?;
    let total_pixels = (total_width as usize)
        .checked_mul(total_height as usize)
        .ok_or_else(|| {
            SceneError::new(
                SceneErrorCode::InvalidSize,
                "reference sheet pixel count overflow",
            )
        })?;
    if total_pixels > MAX_REFERENCE_SHEET_PIXELS {
        return Err(SceneError::new(
            SceneErrorCode::InvalidSize,
            "reference sheet pixel count exceeds maximum allowed size",
        ));
    }
    let mut canvas =
        RgbaImage::from_pixel(total_width, total_height, image::Rgba([24, 26, 32, 255]));

    for (panel_index, (bytes, border_rgb, badge_number)) in panels.iter().enumerate() {
        let decoded = image::load_from_memory(bytes).map_err(|error| {
            SceneError::new(
                SceneErrorCode::InvalidImage,
                format!("failed to decode reference image: {error}"),
            )
        })?;
        let resized = decoded
            .resize_exact(
                panel_width,
                panel_height,
                image::imageops::FilterType::Triangle,
            )
            .to_rgba8();
        let origin_x = (panel_index as u32) * (panel_width + border * 2);
        for y in 0..total_height {
            for x in origin_x..(origin_x + panel_width + border * 2) {
                let in_border = x < origin_x + border
                    || x >= origin_x + border + panel_width
                    || y < border
                    || y >= border + panel_height;
                if in_border {
                    canvas.put_pixel(
                        x,
                        y,
                        image::Rgba([border_rgb[0], border_rgb[1], border_rgb[2], 255]),
                    );
                }
            }
        }
        for y in 0..panel_height {
            for x in 0..panel_width {
                let pixel = *resized.get_pixel(x, y);
                canvas.put_pixel(origin_x + border + x, border + y, pixel);
            }
        }
        let raw = canvas.as_mut();
        draw_badge(
            raw,
            total_width,
            total_height,
            (origin_x + border + 24) as i32,
            (border + 24) as i32,
            18,
            *border_rgb,
            *badge_number,
        );
    }

    let mut buffer = Cursor::new(Vec::new());
    canvas
        .write_to(&mut buffer, ImageFormat::Png)
        .map_err(|error| {
            SceneError::new(
                SceneErrorCode::ReadbackFailed,
                format!("failed to encode reference sheet PNG: {error}"),
            )
        })?;
    Ok(buffer.into_inner())
}

struct CameraProjection {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    tan_half_fov: f32,
    aspect: f32,
    width: f32,
    height: f32,
}

impl CameraProjection {
    fn new(camera: OrbitCamera, width: u32, height: u32) -> Self {
        let (right, up, forward) = camera.basis();
        let safe_width = width.max(1);
        let safe_height = height.max(1);
        let raw_fov = camera.fov_degrees();
        let fov_radians = if raw_fov.is_finite() {
            raw_fov.to_radians().clamp(0.1, std::f32::consts::PI - 0.1)
        } else {
            42.0_f32.to_radians()
        };
        Self {
            eye: camera.position(),
            right,
            up,
            forward,
            tan_half_fov: (fov_radians * 0.5).tan(),
            aspect: (safe_width as f32) / (safe_height as f32),
            width: safe_width as f32,
            height: safe_height as f32,
        }
    }

    fn project_point(&self, world: Vec3) -> (Vec2, f32, bool) {
        let relative = world - self.eye;
        let depth = relative.dot(self.forward);
        if depth <= 0.05 {
            return (Vec2::new(-1000.0, -1000.0), depth, false);
        }
        let ndc_x = relative.dot(self.right) / (depth * self.tan_half_fov * self.aspect);
        let ndc_y = relative.dot(self.up) / (depth * self.tan_half_fov);
        let screen_x = (ndc_x * 0.5 + 0.5) * self.width;
        let screen_y = (0.5 - ndc_y * 0.5) * self.height;
        let visible = (-1.2..=1.2).contains(&ndc_x) && (-1.2..=1.2).contains(&ndc_y);
        (Vec2::new(screen_x, screen_y), depth, visible)
    }

    fn pixel_ray(&self, pixel_x: f32, pixel_y: f32) -> Vec3 {
        let ndc_x = ((pixel_x + 0.5) / self.width) * 2.0 - 1.0;
        let ndc_y = 1.0 - ((pixel_y + 0.5) / self.height) * 2.0;
        (self.forward
            + self.right * (ndc_x * self.tan_half_fov * self.aspect)
            + self.up * (ndc_y * self.tan_half_fov))
            .normalize_or(self.forward)
    }

    fn clip_segment_to_near_plane(&self, start: Vec3, end: Vec3) -> Option<(Vec3, Vec3)> {
        const NEAR_PLANE: f32 = 0.08;
        let depth_start = (start - self.eye).dot(self.forward);
        let depth_end = (end - self.eye).dot(self.forward);
        if depth_start < NEAR_PLANE && depth_end < NEAR_PLANE {
            return None;
        }
        if depth_start >= NEAR_PLANE && depth_end >= NEAR_PLANE {
            return Some((start, end));
        }
        let delta = depth_end - depth_start;
        if delta.abs() <= 1.0e-6 {
            return None;
        }
        let factor = ((NEAR_PLANE - depth_start) / delta).clamp(0.0, 1.0);
        let clipped = start.lerp(end, factor);
        if depth_start < NEAR_PLANE {
            Some((clipped, end))
        } else {
            Some((start, clipped))
        }
    }

    fn world_radius_to_pixels(&self, world_radius: f32, depth: f32) -> f32 {
        if depth <= 0.05 {
            return 0.0;
        }
        (world_radius / (depth * self.tan_half_fov)) * (self.height * 0.5)
    }
}

fn rasterize_pose_scene(
    scene: &PoseScene,
    camera: OrbitCamera,
    size: PreviewSize,
    channel: PoseRenderChannel,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, SceneError> {
    if cancel.is_cancelled() {
        return Err(SceneError::new(
            SceneErrorCode::Cancelled,
            "pose render cancelled",
        ));
    }
    let width = size.width();
    let height = size.height();
    let pixel_count = (width as usize) * (height as usize);
    let mut rgba = vec![0u8; pixel_count * 4];
    let mut depth_buffer = vec![f32::INFINITY; pixel_count];

    let background = match channel {
        PoseRenderChannel::Mannequin => [236u8, 239, 244, 255],
        PoseRenderChannel::Depth => [0u8, 0, 0, 255],
        PoseRenderChannel::OpenPose => [0u8, 0, 0, 255],
    };
    for chunk in rgba.chunks_mut(4) {
        chunk.copy_from_slice(&background);
    }

    let projection = CameraProjection::new(camera, width, height);

    if channel == PoseRenderChannel::Mannequin {
        draw_ground_grid(&mut rgba, width, height, &projection);
    }

    if channel == PoseRenderChannel::OpenPose {
        draw_openpose_skeletons(&mut rgba, width, height, scene, &projection);
        return Ok(rgba);
    }

    let mut capsules = Vec::new();
    for (subject_index, subject) in scene.subjects.iter().enumerate() {
        capsules.extend(build_subject_capsules(subject_index, subject.proportions));
    }

    let light_key = Vec3::new(0.45, 0.78, 0.42).normalize_or(Vec3::UNIT_Y);
    let light_rim = Vec3::new(-0.55, 0.40, -0.72).normalize_or(Vec3::UNIT_Y);

    for prop in &scene.props {
        if cancel.is_cancelled() {
            return Err(SceneError::new(
                SceneErrorCode::Cancelled,
                "pose render cancelled",
            ));
        }
        rasterize_prop_box(
            &mut rgba,
            &mut depth_buffer,
            width,
            height,
            prop.center,
            prop.half_extents,
            prop.color_rgb,
            &projection,
            channel,
        );
    }

    for capsule in &capsules {
        if cancel.is_cancelled() {
            return Err(SceneError::new(
                SceneErrorCode::Cancelled,
                "pose render cancelled",
            ));
        }
        let subject = &scene.subjects[capsule.subject_index];
        rasterize_capsule(
            &mut rgba,
            &mut depth_buffer,
            width,
            height,
            subject,
            *capsule,
            &projection,
            light_key,
            light_rim,
            channel,
        );
    }

    if channel == PoseRenderChannel::Mannequin {
        overlay_identity_badges(&mut rgba, width, height, scene, &projection);
    }

    Ok(rgba)
}

fn overlay_identity_badges(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    scene: &PoseScene,
    projection: &CameraProjection,
) {
    if !scene.show_identity_badges || scene.subjects.len() <= 1 {
        return;
    }
    for (index, subject) in scene.subjects.iter().enumerate() {
        let head_pos = subject.joint_position(SkeletonJoint::Head) + Vec3::new(0.0, 0.24, 0.0);
        let (screen_pos, _, visible) = projection.project_point(head_pos);
        if visible {
            let badge_radius = ((height as f32) * 0.026).clamp(10.0, 20.0) as i32;
            draw_badge(
                rgba,
                width,
                height,
                screen_pos.x.round() as i32,
                screen_pos.y.round() as i32,
                badge_radius,
                subject.color_rgb,
                index + 1,
            );
        }
    }
}

fn draw_ground_grid(rgba: &mut [u8], width: u32, height: u32, projection: &CameraProjection) {
    let line_color = [212u8, 218, 226];
    for step in -4..=4 {
        let coord = step as f32 * 0.5;
        draw_world_line(
            rgba,
            width,
            height,
            Vec3::new(coord, 0.0, -2.0),
            Vec3::new(coord, 0.0, 2.0),
            line_color,
            1,
            projection,
        );
        draw_world_line(
            rgba,
            width,
            height,
            Vec3::new(-2.0, 0.0, coord),
            Vec3::new(2.0, 0.0, coord),
            line_color,
            1,
            projection,
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "world line rasterizer passes the framebuffer and precomputed projection without allocation"
)]
fn draw_world_line(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    start: Vec3,
    end: Vec3,
    color: [u8; 3],
    thickness: i32,
    projection: &CameraProjection,
) {
    let Some((clipped_start, clipped_end)) = projection.clip_segment_to_near_plane(start, end)
    else {
        return;
    };
    let (screen_start, _, _) = projection.project_point(clipped_start);
    let (screen_end, _, _) = projection.project_point(clipped_end);
    draw_screen_line(
        rgba,
        width,
        height,
        screen_start,
        screen_end,
        color,
        thickness,
    );
}

fn clip_screen_segment(
    start: Vec2,
    end: Vec2,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
) -> Option<(Vec2, Vec2)> {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return None;
    }
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    let edges = [
        (-dx, start.x - min_x),
        (dx, max_x - start.x),
        (-dy, start.y - min_y),
        (dy, max_y - start.y),
    ];
    for (p, q) in edges {
        if p.abs() <= 1.0e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return None;
                }
                t0 = t0.max(t);
            } else {
                if t < t0 {
                    return None;
                }
                t1 = t1.min(t);
            }
        }
    }
    Some((
        Vec2::new(start.x + dx * t0, start.y + dy * t0),
        Vec2::new(start.x + dx * t1, start.y + dy * t1),
    ))
}

fn draw_screen_line(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    start: Vec2,
    end: Vec2,
    color: [u8; 3],
    thickness: i32,
) {
    let radius = (thickness - 1).max(0);
    let pad = radius as f32 + 1.0;
    let Some((clipped_start, clipped_end)) = clip_screen_segment(
        start,
        end,
        -pad,
        width as f32 + pad,
        -pad,
        height as f32 + pad,
    ) else {
        return;
    };
    let delta_x = clipped_end.x - clipped_start.x;
    let delta_y = clipped_end.y - clipped_start.y;
    let steps = delta_x.abs().max(delta_y.abs()).ceil().max(1.0) as i32;
    for step in 0..=steps {
        let factor = step as f32 / steps as f32;
        let center_x = (clipped_start.x + delta_x * factor).round() as i32;
        let center_y = (clipped_start.y + delta_y * factor).round() as i32;
        for offset_y in -radius..=radius {
            for offset_x in -radius..=radius {
                let pixel_x = center_x + offset_x;
                let pixel_y = center_y + offset_y;
                if pixel_x >= 0
                    && pixel_y >= 0
                    && (pixel_x as u32) < width
                    && (pixel_y as u32) < height
                {
                    let index = ((pixel_y as u32) * width + (pixel_x as u32)) as usize * 4;
                    rgba[index] = color[0];
                    rgba[index + 1] = color[1];
                    rgba[index + 2] = color[2];
                    rgba[index + 3] = 255;
                }
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "capsule rasterizer passes precomputed camera and light vectors without heap allocation"
)]
fn rasterize_capsule(
    rgba: &mut [u8],
    depth_buffer: &mut [f32],
    width: u32,
    height: u32,
    subject: &PoseSubject,
    capsule: CapsuleSegment,
    projection: &CameraProjection,
    light_key: Vec3,
    light_rim: Vec3,
    channel: PoseRenderChannel,
) {
    let start_world = subject.joint_position(capsule.start_joint);
    let end_world = subject.joint_position(capsule.end_joint);
    let Some((clipped_start, clipped_end)) =
        projection.clip_segment_to_near_plane(start_world, end_world)
    else {
        return;
    };
    let (start_2d, start_depth, _) = projection.project_point(clipped_start);
    let (end_2d, end_depth, _) = projection.project_point(clipped_end);
    if !start_2d.x.is_finite()
        || !start_2d.y.is_finite()
        || !end_2d.x.is_finite()
        || !end_2d.y.is_finite()
        || width == 0
        || height == 0
    {
        return;
    }

    let start_radius_px = projection.world_radius_to_pixels(capsule.radius, start_depth.max(0.1));
    let end_radius_px = projection.world_radius_to_pixels(capsule.radius, end_depth.max(0.1));
    let max_radius_px = start_radius_px.max(end_radius_px).max(1.5);

    let raw_min_x = (start_2d.x.min(end_2d.x) - max_radius_px - 1.0).floor();
    let raw_max_x = (start_2d.x.max(end_2d.x) + max_radius_px + 1.0).ceil();
    let raw_min_y = (start_2d.y.min(end_2d.y) - max_radius_px - 1.0).floor();
    let raw_max_y = (start_2d.y.max(end_2d.y) + max_radius_px + 1.0).ceil();
    let max_bound_x = (width - 1) as f32;
    let max_bound_y = (height - 1) as f32;
    if raw_max_x < 0.0 || raw_min_x > max_bound_x || raw_max_y < 0.0 || raw_min_y > max_bound_y {
        return;
    }

    let min_x = raw_min_x.max(0.0) as u32;
    let max_x = raw_max_x.min(max_bound_x) as u32;
    let min_y = raw_min_y.max(0.0) as u32;
    let max_y = raw_max_y.min(max_bound_y) as u32;

    let seg_x = end_2d.x - start_2d.x;
    let seg_y = end_2d.y - start_2d.y;
    let seg_len_sq = seg_x * seg_x + seg_y * seg_y;
    let base_color = [
        subject.color_rgb[0] as f32 / 255.0,
        subject.color_rgb[1] as f32 / 255.0,
        subject.color_rgb[2] as f32 / 255.0,
    ];

    for pixel_y in min_y..=max_y {
        let sample_y = pixel_y as f32 + 0.5;
        for pixel_x in min_x..=max_x {
            let sample_x = pixel_x as f32 + 0.5;
            let parameter = if seg_len_sq > 1.0e-5 {
                (((sample_x - start_2d.x) * seg_x + (sample_y - start_2d.y) * seg_y) / seg_len_sq)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let closest_x = start_2d.x + seg_x * parameter;
            let closest_y = start_2d.y + seg_y * parameter;
            let local_radius = start_radius_px + (end_radius_px - start_radius_px) * parameter;
            if local_radius <= 0.5 {
                continue;
            }
            let offset_x = (sample_x - closest_x) / local_radius;
            let offset_y = (sample_y - closest_y) / local_radius;
            let radial_sq = offset_x * offset_x + offset_y * offset_y;
            if radial_sq > 1.0 {
                continue;
            }
            let normal_z = (1.0 - radial_sq).sqrt();
            let center_depth = start_depth + (end_depth - start_depth) * parameter;
            let pixel_depth = center_depth - normal_z * capsule.radius;
            let flat_index = (pixel_y * width + pixel_x) as usize;
            if pixel_depth >= depth_buffer[flat_index] {
                continue;
            }
            depth_buffer[flat_index] = pixel_depth;
            let byte_index = flat_index * 4;

            match channel {
                PoseRenderChannel::Depth => {
                    let normalized = (1.0 - ((pixel_depth - 0.6) / 6.0)).clamp(0.0, 1.0);
                    let gray = (normalized * 255.0).round() as u8;
                    rgba[byte_index] = gray;
                    rgba[byte_index + 1] = gray;
                    rgba[byte_index + 2] = gray;
                    rgba[byte_index + 3] = 255;
                }
                PoseRenderChannel::Mannequin | PoseRenderChannel::OpenPose => {
                    let world_normal = (projection.right * offset_x
                        - projection.up * offset_y
                        - projection.forward * normal_z)
                        .normalize_or(Vec3::UNIT_Y);
                    let diffuse = world_normal.dot(light_key).max(0.0);
                    let rim = world_normal.dot(light_rim).max(0.0) * 0.35;
                    let joint_shade = if parameter < 0.14 || parameter > 0.86 {
                        0.88
                    } else {
                        1.0
                    };
                    let intensity = (0.28 + diffuse * 0.68 + rim) * joint_shade;
                    rgba[byte_index] = ((base_color[0] * intensity).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[byte_index + 1] =
                        ((base_color[1] * intensity).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[byte_index + 2] =
                        ((base_color[2] * intensity).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[byte_index + 3] = 255;
                }
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "prop box rasterizer passes precomputed buffers and projection without allocation"
)]
fn rasterize_prop_box(
    rgba: &mut [u8],
    depth_buffer: &mut [f32],
    width: u32,
    height: u32,
    center: Vec3,
    half_extents: Vec3,
    color_rgb: [u8; 3],
    projection: &CameraProjection,
    channel: PoseRenderChannel,
) {
    let half_extents = Vec3::new(
        half_extents.x.abs(),
        half_extents.y.abs(),
        half_extents.z.abs(),
    );
    let min_bound = center - half_extents;
    let max_bound = center + half_extents;
    let corners = [
        Vec3::new(-half_extents.x, -half_extents.y, -half_extents.z),
        Vec3::new(half_extents.x, -half_extents.y, -half_extents.z),
        Vec3::new(-half_extents.x, half_extents.y, -half_extents.z),
        Vec3::new(half_extents.x, half_extents.y, -half_extents.z),
        Vec3::new(-half_extents.x, -half_extents.y, half_extents.z),
        Vec3::new(half_extents.x, -half_extents.y, half_extents.z),
        Vec3::new(-half_extents.x, half_extents.y, half_extents.z),
        Vec3::new(half_extents.x, half_extents.y, half_extents.z),
    ];
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any_in_front = false;
    let mut any_behind = false;
    for corner in corners {
        let (screen, depth, _) = projection.project_point(center + corner);
        if depth <= 0.05 {
            any_behind = true;
            continue;
        }
        any_in_front = true;
        min_x = min_x.min(screen.x);
        max_x = max_x.max(screen.x);
        min_y = min_y.min(screen.y);
        max_y = max_y.max(screen.y);
    }
    if !any_in_front {
        return;
    }
    let (start_x, end_x, start_y, end_y) = if any_behind {
        (0, width.saturating_sub(1), 0, height.saturating_sub(1))
    } else {
        (
            min_x.floor().max(0.0) as u32,
            max_x.ceil().min((width.saturating_sub(1)) as f32) as u32,
            min_y.floor().max(0.0) as u32,
            max_y.ceil().min((height.saturating_sub(1)) as f32) as u32,
        )
    };
    let light_key = Vec3::new(0.45, 0.78, 0.42).normalize_or(Vec3::UNIT_Y);
    let light_rim = Vec3::new(-0.55, 0.40, -0.72).normalize_or(Vec3::UNIT_Y);
    for pixel_y in start_y..=end_y {
        for pixel_x in start_x..=end_x {
            let direction = projection.pixel_ray(pixel_x as f32, pixel_y as f32);
            let mut near = 0.0f32;
            let mut far = f32::INFINITY;
            let mut hit_axis = 0usize;
            let mut hit_sign = 1.0f32;
            let mut hit = true;
            for axis in 0..3 {
                let origin = axis_value(projection.eye, axis);
                let component = axis_value(direction, axis);
                let minimum = axis_value(min_bound, axis);
                let maximum = axis_value(max_bound, axis);
                if component.abs() <= 1.0e-6 {
                    if origin < minimum || origin > maximum {
                        hit = false;
                        break;
                    }
                    continue;
                }
                let mut first = (minimum - origin) / component;
                let mut second = (maximum - origin) / component;
                if first > second {
                    std::mem::swap(&mut first, &mut second);
                }
                if first > near {
                    near = first;
                    hit_axis = axis;
                    hit_sign = if component > 0.0 { -1.0 } else { 1.0 };
                }
                far = far.min(second);
                if near > far {
                    hit = false;
                    break;
                }
            }
            if !hit || !far.is_finite() || near <= 0.05 {
                continue;
            }
            let camera_depth = near * direction.dot(projection.forward);
            let flat_index = (pixel_y * width + pixel_x) as usize;
            if camera_depth >= depth_buffer[flat_index] {
                continue;
            }
            depth_buffer[flat_index] = camera_depth;
            let byte_index = flat_index * 4;
            if channel == PoseRenderChannel::Depth {
                let normalized = (1.0 - ((camera_depth - 0.6) / 6.0)).clamp(0.0, 1.0);
                let gray = (normalized * 255.0).round() as u8;
                rgba[byte_index] = gray;
                rgba[byte_index + 1] = gray;
                rgba[byte_index + 2] = gray;
                rgba[byte_index + 3] = 255;
            } else {
                let normal = match hit_axis {
                    0 => Vec3::new(hit_sign, 0.0, 0.0),
                    1 => Vec3::new(0.0, hit_sign, 0.0),
                    _ => Vec3::new(0.0, 0.0, hit_sign),
                };
                let diffuse = normal.dot(light_key).max(0.0);
                let rim = normal.dot(light_rim).max(0.0) * 0.28;
                let intensity = 0.34 + diffuse * 0.66 + rim;
                rgba[byte_index] = (color_rgb[0] as f32 * intensity).clamp(0.0, 255.0) as u8;
                rgba[byte_index + 1] = (color_rgb[1] as f32 * intensity).clamp(0.0, 255.0) as u8;
                rgba[byte_index + 2] = (color_rgb[2] as f32 * intensity).clamp(0.0, 255.0) as u8;
                rgba[byte_index + 3] = 255;
            }
        }
    }
}

fn axis_value(vector: Vec3, axis: usize) -> f32 {
    match axis {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    }
}

fn draw_openpose_skeletons(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    scene: &PoseScene,
    projection: &CameraProjection,
) {
    let limbs: [(SkeletonJoint, SkeletonJoint, [u8; 3]); 16] = [
        (SkeletonJoint::Neck, SkeletonJoint::Head, [255, 0, 85]),
        (
            SkeletonJoint::Neck,
            SkeletonJoint::ShoulderRight,
            [255, 85, 0],
        ),
        (
            SkeletonJoint::ShoulderRight,
            SkeletonJoint::UpperArmRight,
            [255, 170, 0],
        ),
        (
            SkeletonJoint::UpperArmRight,
            SkeletonJoint::ForearmRight,
            [255, 255, 0],
        ),
        (
            SkeletonJoint::ForearmRight,
            SkeletonJoint::HandRight,
            [170, 255, 0],
        ),
        (
            SkeletonJoint::Neck,
            SkeletonJoint::ShoulderLeft,
            [85, 255, 0],
        ),
        (
            SkeletonJoint::ShoulderLeft,
            SkeletonJoint::UpperArmLeft,
            [0, 255, 0],
        ),
        (
            SkeletonJoint::UpperArmLeft,
            SkeletonJoint::ForearmLeft,
            [0, 255, 85],
        ),
        (
            SkeletonJoint::ForearmLeft,
            SkeletonJoint::HandLeft,
            [0, 255, 170],
        ),
        (SkeletonJoint::Neck, SkeletonJoint::Pelvis, [0, 255, 255]),
        (
            SkeletonJoint::Pelvis,
            SkeletonJoint::ThighRight,
            [0, 170, 255],
        ),
        (
            SkeletonJoint::ThighRight,
            SkeletonJoint::ShinRight,
            [0, 85, 255],
        ),
        (
            SkeletonJoint::ShinRight,
            SkeletonJoint::FootRight,
            [0, 0, 255],
        ),
        (
            SkeletonJoint::Pelvis,
            SkeletonJoint::ThighLeft,
            [85, 0, 255],
        ),
        (
            SkeletonJoint::ThighLeft,
            SkeletonJoint::ShinLeft,
            [170, 0, 255],
        ),
        (
            SkeletonJoint::ShinLeft,
            SkeletonJoint::FootLeft,
            [255, 0, 255],
        ),
    ];
    let thickness = ((height as f32) * 0.008).clamp(2.0, 6.0) as i32;
    for subject in &scene.subjects {
        for (start_joint, end_joint, color) in limbs {
            draw_world_line(
                rgba,
                width,
                height,
                subject.joint_position(start_joint),
                subject.joint_position(end_joint),
                color,
                thickness,
                projection,
            );
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "badge helper draws a numbered circular marker directly into an RGBA buffer"
)]
fn draw_badge(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    center_x: i32,
    center_y: i32,
    radius: i32,
    fill_rgb: [u8; 3],
    number: usize,
) {
    if radius <= 0 {
        return;
    }
    let min_coord = -i64::from(radius);
    let max_x = i64::from(width) + i64::from(radius);
    let max_y = i64::from(height) + i64::from(radius);
    if i64::from(center_x) < min_coord
        || i64::from(center_x) > max_x
        || i64::from(center_y) < min_coord
        || i64::from(center_y) > max_y
    {
        return;
    }
    let radius_sq = radius * radius;
    let border_sq = (radius - 2).max(1) * (radius - 2).max(1);
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let dist_sq = dx * dx + dy * dy;
            if dist_sq > radius_sq {
                continue;
            }
            let pixel_x = center_x + dx;
            let pixel_y = center_y + dy;
            if pixel_x < 0 || pixel_y < 0 || (pixel_x as u32) >= width || (pixel_y as u32) >= height
            {
                continue;
            }
            let index = ((pixel_y as u32) * width + (pixel_x as u32)) as usize * 4;
            let color = if dist_sq > border_sq {
                [255, 255, 255]
            } else {
                fill_rgb
            };
            rgba[index] = color[0];
            rgba[index + 1] = color[1];
            rgba[index + 2] = color[2];
            rgba[index + 3] = 255;
        }
    }

    let glyph = digit_bitmap(number);
    let scale = (radius / 6).max(1);
    let origin_x = center_x - (3 * scale) / 2;
    let origin_y = center_y - (5 * scale) / 2;
    for (row_index, row_bits) in glyph.iter().enumerate() {
        for col_index in 0..3 {
            if (row_bits & (1 << (2 - col_index))) == 0 {
                continue;
            }
            for sy in 0..scale {
                for sx in 0..scale {
                    let pixel_x = origin_x + col_index * scale + sx;
                    let pixel_y = origin_y + (row_index as i32) * scale + sy;
                    if pixel_x >= 0
                        && pixel_y >= 0
                        && (pixel_x as u32) < width
                        && (pixel_y as u32) < height
                    {
                        let index = ((pixel_y as u32) * width + (pixel_x as u32)) as usize * 4;
                        rgba[index] = 255;
                        rgba[index + 1] = 255;
                        rgba[index + 2] = 255;
                        rgba[index + 3] = 255;
                    }
                }
            }
        }
    }
}

fn digit_bitmap(number: usize) -> [u8; 5] {
    match number {
        1 => [0b010, 0b110, 0b010, 0b010, 0b111],
        2 => [0b111, 0b001, 0b111, 0b100, 0b111],
        3 => [0b111, 0b001, 0b111, 0b001, 0b111],
        4 => [0b101, 0b101, 0b111, 0b001, 0b001],
        _ => [0b111, 0b101, 0b101, 0b101, 0b111],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_reference_sheet_rejects_excessive_pixel_count() {
        let error = compose_color_coded_reference_sheet(&[(&[], [74, 144, 217], 1)], 4096, 4096)
            .expect_err("expected validation error");
        assert_eq!(error.code(), SceneErrorCode::InvalidSize);
    }

    #[test]
    fn pick_joint_returns_none_for_non_finite_cursor_or_radius() {
        let projection = PoseInteractionProjection {
            viewport_width: 256,
            viewport_height: 256,
            joints: vec![ProjectedJoint {
                screen_position: Vec2::new(64.0, 64.0),
                depth: 1.0,
                visible: true,
                ..ProjectedJoint::default()
            }],
        };
        assert!(
            projection
                .pick_joint(Vec2::new(f32::NAN, 64.0), 20.0)
                .is_none()
        );
        assert!(
            projection
                .pick_joint(Vec2::new(64.0, 64.0), f32::NAN)
                .is_none()
        );
        assert!(projection.pick_joint(Vec2::new(64.0, 64.0), -1.0).is_none());
        assert!(projection.pick_joint(Vec2::new(64.0, 64.0), 20.0).is_some());
    }
}
