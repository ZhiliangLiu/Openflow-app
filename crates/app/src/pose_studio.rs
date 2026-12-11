use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use project_model::{SymbolId, escape_xml_attribute, escape_xml_text};
use scene::{
    CompiledPosePrompt, JointDragTarget, OrbitCamera, PhysicsSolveReport,
    PoseInteractionProjection, PoseRenderChannel, PoseRenderer, PoseScene, PoseStudioDocument,
    PreviewFrame, PreviewQuality, PreviewSize, SceneConfig, SceneContext,
    compose_color_coded_reference_sheet, solve_pose_scene,
};
use types::CancellationToken;
use workspace::WorkspacePath;

use crate::project_transaction::{ProjectPatch, ProjectTransaction, TransactionReceipt};
use crate::semantic_canvas::SemanticInputBindingRequest;
use crate::{AppError, AppHandle, app_error};

pub(crate) struct PoseStudioCoordinator {
    renderer: PoseRenderer,
    latest_sequence: AtomicU64,
}

impl PoseStudioCoordinator {
    pub(crate) fn new() -> Self {
        let context = SceneContext::new_sync(SceneConfig::new());
        Self {
            renderer: PoseRenderer::from_context(context),
            latest_sequence: AtomicU64::new(0),
        }
    }

    fn next_sequence(&self) -> u64 {
        self.latest_sequence.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn is_latest(&self, sequence: u64) -> bool {
        self.latest_sequence.load(Ordering::Acquire) == sequence
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PosePreviewOutput {
    pub frame: PreviewFrame,
    pub projection: PoseInteractionProjection,
    pub compiled_prompt: CompiledPosePrompt,
    pub sequence: u64,
    pub superseded: bool,
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PoseDragOutcome {
    pub scene: PoseScene,
    pub report: PhysicsSolveReport,
    pub projection: PoseInteractionProjection,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PoseAdoptionRequest {
    pose_id: SymbolId,
    display_name: String,
    scene: PoseScene,
    camera: OrbitCamera,
    export_size: PreviewSize,
    target_image_node: Option<SymbolId>,
    bind_depth_control: bool,
    compose_two_slot_reference_sheet: bool,
}

impl PoseAdoptionRequest {
    pub fn new(
        pose_id: SymbolId,
        display_name: impl Into<String>,
        scene: PoseScene,
        camera: OrbitCamera,
        export_size: PreviewSize,
    ) -> Self {
        Self {
            pose_id,
            display_name: display_name.into(),
            scene,
            camera,
            export_size,
            target_image_node: None,
            bind_depth_control: true,
            compose_two_slot_reference_sheet: false,
        }
    }

    pub fn with_target_image_node(mut self, node: SymbolId) -> Self {
        self.target_image_node = Some(node);
        self
    }

    pub fn with_depth_control(mut self, bind_depth_control: bool) -> Self {
        self.bind_depth_control = bind_depth_control;
        self
    }

    pub fn with_composite_sheet(mut self, compose_two_slot_reference_sheet: bool) -> Self {
        self.compose_two_slot_reference_sheet = compose_two_slot_reference_sheet;
        self
    }

    pub fn pose_id(&self) -> &SymbolId {
        &self.pose_id
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn scene(&self) -> &PoseScene {
        &self.scene
    }

    pub fn camera(&self) -> OrbitCamera {
        self.camera
    }

    pub fn export_size(&self) -> PreviewSize {
        self.export_size
    }

    pub fn target_image_node(&self) -> Option<&SymbolId> {
        self.target_image_node.as_ref()
    }

    pub fn bind_depth_control(&self) -> bool {
        self.bind_depth_control
    }

    pub fn compose_two_slot_reference_sheet(&self) -> bool {
        self.compose_two_slot_reference_sheet
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PoseAdoptionReceipt {
    pose_id: SymbolId,
    entity_path: WorkspacePath,
    render_media_path: WorkspacePath,
    depth_media_path: WorkspacePath,
    openpose_media_path: WorkspacePath,
    reference_sheet_path: Option<WorkspacePath>,
    compiled_prompt: CompiledPosePrompt,
    entity_transaction: TransactionReceipt,
    node_binding_transaction: Option<TransactionReceipt>,
}

impl PoseAdoptionReceipt {
    pub fn pose_id(&self) -> &SymbolId {
        &self.pose_id
    }

    pub fn entity_path(&self) -> &WorkspacePath {
        &self.entity_path
    }

    pub fn render_media_path(&self) -> &WorkspacePath {
        &self.render_media_path
    }

    pub fn depth_media_path(&self) -> &WorkspacePath {
        &self.depth_media_path
    }

    pub fn openpose_media_path(&self) -> &WorkspacePath {
        &self.openpose_media_path
    }

    pub fn reference_sheet_path(&self) -> Option<&WorkspacePath> {
        self.reference_sheet_path.as_ref()
    }

    pub fn compiled_prompt(&self) -> &CompiledPosePrompt {
        &self.compiled_prompt
    }

    pub fn entity_transaction(&self) -> &TransactionReceipt {
        &self.entity_transaction
    }

    pub fn node_binding_transaction(&self) -> Option<&TransactionReceipt> {
        self.node_binding_transaction.as_ref()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LoadedPoseDocument {
    pose_id: SymbolId,
    document: PoseStudioDocument,
}

impl LoadedPoseDocument {
    pub fn pose_id(&self) -> &SymbolId {
        &self.pose_id
    }

    pub fn document(&self) -> &PoseStudioDocument {
        &self.document
    }
}

impl AppHandle {
    #[expect(
        clippy::too_many_arguments,
        reason = "pose preview passes the scene, camera, viewport, quality, channel and prompt mode explicitly"
    )]
    pub async fn pose_render_preview(
        &self,
        scene: PoseScene,
        camera: OrbitCamera,
        size: PreviewSize,
        quality: PreviewQuality,
        channel: PoseRenderChannel,
        use_composite_sheet_prompt: bool,
        cancel: CancellationToken,
    ) -> Result<PosePreviewOutput, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let coordinator = Arc::clone(&handle.0.pose_studio);
            let sequence = coordinator.next_sequence();
            let (frame, projection) = coordinator
                .renderer
                .render(&scene, camera, size, quality, channel, cancel)
                .await
                .map_err(AppError::from)?;
            let effective_sheet = use_composite_sheet_prompt && scene.subjects.len() > 1;
            let include_depth_map = !effective_sheet;
            let compiled_prompt = scene::build_pose_prompt_with_slots(
                &scene,
                camera,
                effective_sheet,
                include_depth_map,
            )
            .map_err(AppError::from)?;
            let superseded = !coordinator.is_latest(sequence);
            Ok(PosePreviewOutput {
                frame,
                projection,
                compiled_prompt,
                sequence,
                superseded,
            })
        })
        .await
    }

    pub fn pose_drag_joint(
        &self,
        mut scene: PoseScene,
        camera: OrbitCamera,
        viewport_size: PreviewSize,
        drag_target: Option<&JointDragTarget>,
    ) -> Result<PoseDragOutcome, AppError> {
        let report = solve_pose_scene(&mut scene, drag_target).map_err(AppError::from)?;
        let projection = self
            .0
            .pose_studio
            .renderer
            .project_interaction(&scene, camera, viewport_size)
            .map_err(AppError::from)?;
        Ok(PoseDragOutcome {
            scene,
            report,
            projection,
        })
    }

    pub fn pose_project_gizmo(
        &self,
        scene: &PoseScene,
        camera: OrbitCamera,
        viewport_size: PreviewSize,
        subject_id: &str,
        joint: scene::SkeletonJoint,
        axis_length: f32,
    ) -> Result<Option<scene::ProjectedGizmoAxes>, AppError> {
        let Some(subject) = scene
            .subjects
            .iter()
            .find(|subject| subject.subject_id == subject_id)
        else {
            return Ok(None);
        };
        Ok(self.0.pose_studio.renderer.project_gizmo_axes(
            subject.joint_position(joint),
            camera,
            viewport_size,
            axis_length,
        ))
    }

    pub async fn pose_adopt_to_image_node(
        &self,
        request: PoseAdoptionRequest,
        cancel: CancellationToken,
    ) -> Result<PoseAdoptionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            request.scene().validate().map_err(AppError::from)?;
            let use_composite_sheet =
                request.compose_two_slot_reference_sheet() && request.scene().subjects.len() > 1;
            let effective_bind_depth = request.bind_depth_control() && !use_composite_sheet;
            let preflight_snapshot = handle.semantic_snapshot()?;
            validate_adoption_targets(
                request.scene(),
                request.target_image_node(),
                &preflight_snapshot,
            )?;

            let exported = handle
                .0
                .pose_studio
                .renderer
                .export_bundle_with_slots(
                    request.scene(),
                    request.camera(),
                    request.export_size(),
                    use_composite_sheet,
                    effective_bind_depth,
                    cancel.clone(),
                )
                .await
                .map_err(AppError::from)?;

            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            validate_adoption_targets(request.scene(), request.target_image_node(), &snapshot)?;

            let reference_sheet_bytes = if use_composite_sheet {
                let sheet = build_character_sheet_from_snapshot(
                    request.scene(),
                    &snapshot,
                    &workspace,
                    &cancel,
                )
                .await?;
                if sheet.is_none() {
                    return Err(app_error("scene.invalid_image"));
                }
                sheet
            } else {
                None
            };

            let pose_id_text = request.pose_id().as_str();
            let poses_directory = WorkspacePath::parse("entities/poses")?;
            match workspace.create_directory(&poses_directory).await {
                Ok(()) => {}
                Err(workspace::WorkspaceError::AlreadyExists) => {}
                Err(error) => return Err(error.into()),
            }
            let entity_path = WorkspacePath::parse(&format!("entities/poses/{pose_id_text}.xml"))?;
            let render_media_path =
                WorkspacePath::parse(&format!("media/imports/{pose_id_text}-render.png"))?;
            let depth_media_path =
                WorkspacePath::parse(&format!("media/imports/{pose_id_text}-depth.png"))?;
            let openpose_media_path =
                WorkspacePath::parse(&format!("media/imports/{pose_id_text}-openpose.png"))?;
            let pose_json_path =
                WorkspacePath::parse(&format!("media/imports/{pose_id_text}.pose.json"))?;

            let existing_entity_revision =
                read_current_revision(&workspace, &entity_path, &cancel).await?;
            let existing_render_revision =
                read_current_revision(&workspace, &render_media_path, &cancel).await?;
            let existing_depth_revision =
                read_current_revision(&workspace, &depth_media_path, &cancel).await?;
            let existing_openpose_revision =
                read_current_revision(&workspace, &openpose_media_path, &cancel).await?;
            let existing_json_revision =
                read_current_revision(&workspace, &pose_json_path, &cancel).await?;

            let pose_document = PoseStudioDocument::new(
                request.scene().clone(),
                request.camera(),
                use_composite_sheet,
            );
            let pose_json_bytes = serde_json::to_vec_pretty(&pose_document)
                .map_err(|_| app_error("scene.invalid_pose"))?;

            let mut patches = vec![
                ProjectPatch::write(
                    render_media_path.clone(),
                    exported.mannequin_png,
                    existing_render_revision,
                ),
                ProjectPatch::write(
                    depth_media_path.clone(),
                    exported.depth_png,
                    existing_depth_revision,
                ),
                ProjectPatch::write(
                    openpose_media_path.clone(),
                    exported.openpose_png,
                    existing_openpose_revision,
                ),
                ProjectPatch::write(pose_json_path, pose_json_bytes, existing_json_revision),
            ];

            let reference_sheet_path = match reference_sheet_bytes {
                Some(sheet_bytes) => {
                    let sheet_path =
                        WorkspacePath::parse(&format!("media/imports/{pose_id_text}-sheet.png"))?;
                    let existing_sheet_revision =
                        read_current_revision(&workspace, &sheet_path, &cancel).await?;
                    patches.push(ProjectPatch::write(
                        sheet_path.clone(),
                        sheet_bytes,
                        existing_sheet_revision,
                    ));
                    Some(sheet_path)
                }
                None => None,
            };
            let reference_targets = match &reference_sheet_path {
                Some(_) => vec![format!("{pose_id_text}/sheet")],
                None => request
                    .scene()
                    .subjects
                    .iter()
                    .filter_map(|subject| {
                        subject
                            .entity_reference
                            .as_deref()
                            .and_then(character_reference_target)
                    })
                    .collect::<Vec<_>>(),
            };

            let entity_xml = build_pose_entity_xml(
                request.pose_id(),
                request.display_name(),
                render_media_path.as_str(),
                depth_media_path.as_str(),
                openpose_media_path.as_str(),
                reference_sheet_path.as_ref().map(WorkspacePath::as_str),
                &exported.compiled_prompt.prompt,
            );
            patches.push(ProjectPatch::write(
                entity_path.clone(),
                entity_xml.into_bytes(),
                existing_entity_revision,
            ));

            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let entity_transaction = handle.commit_locked(transaction, cancel.clone()).await?;
            drop(lane);

            let mut node_binding_transaction = None;
            if request.target_image_node().is_some() {
                handle.refresh_semantic_snapshot().await?;
            }
            if let Some(target_node) = request.target_image_node().cloned() {
                let mut bindings = vec![SemanticInputBindingRequest::new(
                    target_node.clone(),
                    "control-pose",
                    format!("{}/render", request.pose_id().as_str()),
                )];
                if effective_bind_depth {
                    bindings.push(SemanticInputBindingRequest::new(
                        target_node.clone(),
                        "control-depth",
                        format!("{}/depth", request.pose_id().as_str()),
                    ));
                }
                for reference in reference_targets {
                    bindings.push(SemanticInputBindingRequest::new(
                        target_node.clone(),
                        "reference-image",
                        reference,
                    ));
                }
                let replaced_roles = [
                    project_model::InputRole::ControlPose,
                    project_model::InputRole::ControlDepth,
                    project_model::InputRole::ReferenceImage,
                ];
                let receipt = handle
                    .replace_semantic_generation_inputs_for_roles(
                        target_node,
                        &replaced_roles,
                        bindings,
                        cancel,
                    )
                    .await?;
                node_binding_transaction = Some(receipt);
            }

            Ok(PoseAdoptionReceipt {
                pose_id: request.pose_id().clone(),
                entity_path,
                render_media_path,
                depth_media_path,
                openpose_media_path,
                reference_sheet_path,
                compiled_prompt: exported.compiled_prompt,
                entity_transaction,
                node_binding_transaction,
            })
        })
        .await
    }

    pub async fn pose_load_for_image_node(
        &self,
        target_node: SymbolId,
        cancel: CancellationToken,
    ) -> Result<Option<LoadedPoseDocument>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let Some(row) = snapshot.row(target_node.as_str()) else {
                return Ok(None);
            };
            if row.category() != project_model::SymbolCategory::GenerationNode
                || row.root() != &target_node
                || !row.members().is_empty()
                || row.generation_kind() != Some(project_model::GenerationKind::Image)
            {
                return Ok(None);
            }
            let node_path = WorkspacePath::parse(row.file())?;
            let content = match workspace.read(&node_path, &cancel).await {
                Ok(content) => content,
                Err(workspace::WorkspaceError::NotFound) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            let (bytes, revision) = content.into_parts();
            let source =
                String::from_utf8(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
            let parsed = project_model::parse_generation_node(&source, revision.as_str());
            let Some(generation) = parsed.value() else {
                return Ok(None);
            };
            let Some(pose_binding) = generation.inputs().iter().find(|binding| {
                project_model::InputRole::parse(binding.role())
                    == Some(project_model::InputRole::ControlPose)
            }) else {
                return Ok(None);
            };
            let Ok(pose_target) = project_model::Target::parse(pose_binding.target()) else {
                return Ok(None);
            };
            let Some(pose_id) = pose_target.root().cloned() else {
                return Ok(None);
            };
            let pose_json_path =
                WorkspacePath::parse(&format!("media/imports/{}.pose.json", pose_id.as_str()))?;
            let json_bytes = match workspace.read(&pose_json_path, &cancel).await {
                Ok(content) => content.into_parts().0,
                Err(workspace::WorkspaceError::NotFound) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            let mut document =
                PoseStudioDocument::parse_json(&json_bytes).map_err(AppError::from)?;
            let sheet_target = format!("{}/sheet", pose_id.as_str());
            let has_sheet_binding = generation.inputs().iter().any(|binding| {
                project_model::InputRole::parse(binding.role())
                    == Some(project_model::InputRole::ReferenceImage)
                    && binding.target() == sheet_target
            });
            if has_sheet_binding {
                document.compose_two_slot_sheet = true;
            }
            Ok(Some(LoadedPoseDocument { pose_id, document }))
        })
        .await
    }
}

fn validate_adoption_targets(
    scene: &PoseScene,
    target_image_node: Option<&SymbolId>,
    snapshot: &crate::SemanticSnapshot,
) -> Result<(), AppError> {
    if let Some(target_node) = target_image_node {
        let row = snapshot
            .row(target_node.as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        if row.category() != project_model::SymbolCategory::GenerationNode
            || row.root() != target_node
            || !row.members().is_empty()
            || row.generation_kind() != Some(project_model::GenerationKind::Image)
        {
            return Err(app_error("project_model.ref.selector_forbidden"));
        }
    }
    for subject in &scene.subjects {
        let Some(cleaned) = subject
            .entity_reference
            .as_deref()
            .and_then(character_reference_target)
        else {
            return Err(app_error("scene.invalid_pose"));
        };
        let target = project_model::Target::parse(&cleaned)
            .map_err(|_| app_error("project_model.ref.unexpected_token"))?;
        let resolved = project_model::resolve(snapshot.core(), &target).map_err(|diagnostic| {
            AppError::builder(types::ErrorCode::from_static(diagnostic.code().as_str())).build()
        })?;
        let has_image = resolved
            .media()
            .is_some_and(|media| media.media_type() == project_model::MediaType::Image);
        if !has_image {
            return Err(app_error("project_model.ref.selector_forbidden"));
        }
    }
    Ok(())
}

fn character_reference_target(reference: &str) -> Option<String> {
    let cleaned = reference
        .trim()
        .trim_start_matches("@{")
        .trim_end_matches('}');
    project_model::Target::parse(cleaned)
        .ok()
        .map(|_| cleaned.to_owned())
}

async fn read_current_revision(
    workspace: &workspace::Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<workspace::FileRevision>, AppError> {
    match workspace.read(path, cancel).await {
        Ok(content) => Ok(Some(content.into_parts().1)),
        Err(workspace::WorkspaceError::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn build_character_sheet_from_snapshot(
    scene: &PoseScene,
    snapshot: &crate::SemanticSnapshot,
    workspace: &workspace::Workspace,
    cancel: &CancellationToken,
) -> Result<Option<Vec<u8>>, AppError> {
    let mut loaded: Vec<(Vec<u8>, [u8; 3], usize)> = Vec::new();
    for (index, subject) in scene.subjects.iter().enumerate() {
        let Some(reference) = subject.entity_reference.as_deref() else {
            continue;
        };
        let cleaned = reference
            .trim()
            .trim_start_matches("@{")
            .trim_end_matches('}');
        let target = match project_model::Target::parse(cleaned) {
            Ok(target) => target,
            Err(error) => {
                logging::warn!(reason = %error.code(), "pose studio character reference skipped");
                continue;
            }
        };
        let resolved = match project_model::resolve(snapshot.core(), &target) {
            Ok(resolved) => resolved,
            Err(error) => {
                logging::warn!(reason = %error.code(), "pose studio character reference skipped");
                continue;
            }
        };
        let Some(media) = resolved.media() else {
            logging::warn!("pose sheet character portrait missing");
            continue;
        };
        let media_path = WorkspacePath::parse(media.path())?;
        match workspace.read(&media_path, cancel).await {
            Ok(content) => {
                let (bytes, _revision) = content.into_parts();
                loaded.push((bytes, subject.color_rgb, index + 1));
            }
            Err(workspace::WorkspaceError::NotFound) => {
                logging::warn!("pose sheet character portrait not found");
                continue;
            }
            Err(error) => return Err(error.into()),
        }
    }
    if loaded.len() != scene.subjects.len() || loaded.len() < 2 {
        return Ok(None);
    }
    let sheet = tokio::task::spawn_blocking(move || {
        let panels: Vec<(&[u8], [u8; 3], usize)> = loaded
            .iter()
            .map(|(bytes, color, badge)| (bytes.as_slice(), *color, *badge))
            .collect();
        compose_color_coded_reference_sheet(&panels, 384, 512)
    })
    .await
    .map_err(|_| app_error("scene.invalid_image"))?
    .map_err(AppError::from)?;
    Ok(Some(sheet))
}

fn build_pose_entity_xml(
    pose_id: &SymbolId,
    display_name: &str,
    render_path: &str,
    depth_path: &str,
    openpose_path: &str,
    sheet_path: Option<&str>,
    compiled_prompt: &str,
) -> String {
    let escaped_name = escape_xml_attribute(display_name);
    let escaped_prompt = escape_xml_text(compiled_prompt);
    let sheet_variant = match sheet_path {
        Some(path) => format!(
            "\n  <variant id=\"sheet\" name=\"Character Reference Sheet\">\n    <desc>Color-bordered numbered character reference sheet matched to mannequin colors.</desc>\n    <media id=\"primary\" src=\"{}\" name=\"Character Reference Sheet\" />\n  </variant>",
            escape_xml_attribute(path)
        ),
        None => String::new(),
    };
    format!(
        "<entity id=\"{}\" kind=\"prop\" name=\"{}\">\n  <variant id=\"default\" name=\"Mannequin Pose\">\n    <desc>{}</desc>\n    <media id=\"primary\" src=\"{}\" name=\"Mannequin Pose\" />\n  </variant>\n  <variant id=\"render\" name=\"Mannequin Pose\">\n    <desc>{}</desc>\n    <media id=\"primary\" src=\"{}\" name=\"Mannequin Pose\" />\n  </variant>\n  <variant id=\"depth\" name=\"Depth Map\">\n    <desc>Depth map exported from 3D Pose Studio.</desc>\n    <media id=\"primary\" src=\"{}\" name=\"Depth Map\" />\n  </variant>\n  <variant id=\"openpose\" name=\"OpenPose Skeleton\">\n    <desc>2D OpenPose skeleton exported from 3D Pose Studio.</desc>\n    <media id=\"primary\" src=\"{}\" name=\"OpenPose Skeleton\" />\n  </variant>{}\n</entity>\n",
        pose_id.as_str(),
        escaped_name,
        escaped_prompt,
        escape_xml_attribute(render_path),
        escaped_prompt,
        escape_xml_attribute(render_path),
        escape_xml_attribute(depth_path),
        escape_xml_attribute(openpose_path),
        sheet_variant,
    )
}
