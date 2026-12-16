use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use project_model::{SymbolId, escape_xml_attribute, escape_xml_text};
use providers::ModelParameterSchema;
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
    #[cfg(feature = "test-support")]
    export_gate: std::sync::Mutex<Option<Arc<PoseExportGate>>>,
}

impl PoseStudioCoordinator {
    pub(crate) fn new() -> Self {
        let context = SceneContext::new_sync(SceneConfig::new());
        Self {
            renderer: PoseRenderer::from_context(context),
            latest_sequence: AtomicU64::new(0),
            #[cfg(feature = "test-support")]
            export_gate: std::sync::Mutex::new(None),
        }
    }

    fn next_sequence(&self) -> u64 {
        self.latest_sequence.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn is_latest(&self, sequence: u64) -> bool {
        self.latest_sequence.load(Ordering::Acquire) == sequence
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn set_export_gate(&self, gate: Option<Arc<PoseExportGate>>) {
        let mut installed = self
            .export_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *installed = gate;
    }

    #[cfg(feature = "test-support")]
    fn export_gate(&self) -> Option<Arc<PoseExportGate>> {
        self.export_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

#[cfg(feature = "test-support")]
pub struct PoseExportGate {
    started: tokio::sync::Semaphore,
    released: tokio::sync::Semaphore,
}

#[cfg(feature = "test-support")]
impl Default for PoseExportGate {
    fn default() -> Self {
        Self {
            started: tokio::sync::Semaphore::new(0),
            released: tokio::sync::Semaphore::new(0),
        }
    }
}

#[cfg(feature = "test-support")]
impl PoseExportGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn wait_started(&self) {
        if let Ok(permit) = self.started.acquire().await {
            permit.forget();
        }
    }

    pub fn release(&self) {
        self.released.add_permits(1);
    }

    fn signal_started(&self) {
        self.started.add_permits(1);
    }

    async fn wait_released(&self) {
        if let Ok(permit) = self.released.acquire().await {
            permit.forget();
        }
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
    target_image_node: Option<project_model::NodeKey>,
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

    pub fn with_target_image_node(mut self, node: project_model::NodeKey) -> Self {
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

    pub fn target_image_node(&self) -> Option<&project_model::NodeKey> {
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
    #[cfg(feature = "test-support")]
    pub fn install_pose_export_gate(&self, gate: Arc<PoseExportGate>) {
        self.0.pose_studio.set_export_gate(Some(gate));
    }

    #[cfg(feature = "test-support")]
    pub fn clear_pose_export_gate(&self) {
        self.0.pose_studio.set_export_gate(None);
    }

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
        let epoch = self.project_epoch()?;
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

            #[cfg(feature = "test-support")]
            if let Some(gate) = handle.0.pose_studio.export_gate() {
                gate.signal_started();
                gate.wait_released().await;
            }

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
            let mut managed_reference_targets = reference_targets.clone();
            for subject in &request.scene().subjects {
                if let Some(target) = subject
                    .entity_reference
                    .as_deref()
                    .and_then(character_reference_target)
                    && !managed_reference_targets.contains(&target)
                {
                    managed_reference_targets.push(target);
                }
            }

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
                for reference in &reference_targets {
                    bindings.push(SemanticInputBindingRequest::new(
                        target_node.clone(),
                        "reference-image",
                        reference.clone(),
                    ));
                }
                let replaced_roles = [
                    project_model::InputRole::ControlPose,
                    project_model::InputRole::ControlDepth,
                    project_model::InputRole::ReferenceImage,
                ];
                let (node_patch, inputs) = handle
                    .replace_semantic_generation_inputs(
                        target_node.clone(),
                        &replaced_roles,
                        &managed_reference_targets,
                        std::slice::from_ref(request.pose_id()),
                        &bindings,
                        &workspace,
                        &snapshot,
                        &cancel,
                    )
                    .await?;
                validate_model_bindings(&handle, &snapshot, &target_node, &inputs)?;
                if let Some(node_patch) = node_patch {
                    patches.push(node_patch);
                }
            }

            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel.clone()).await?;
            drop(lane);
            let node_binding_transaction = request
                .target_image_node()
                .is_some()
                .then(|| receipt.clone());

            Ok(PoseAdoptionReceipt {
                pose_id: request.pose_id().clone(),
                entity_path,
                render_media_path,
                depth_media_path,
                openpose_media_path,
                reference_sheet_path,
                compiled_prompt: exported.compiled_prompt,
                entity_transaction: receipt,
                node_binding_transaction,
            })
        })
        .await
    }

    pub async fn pose_load_for_image_node(
        &self,
        target_node: project_model::NodeKey,
        cancel: CancellationToken,
    ) -> Result<Option<LoadedPoseDocument>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let Some(row) = snapshot
                .core()
                .row_in_scope(target_node.scope(), target_node.id().as_str())
            else {
                return Ok(None);
            };
            if row.category() != project_model::SymbolCategory::GenerationNode
                || row.root() != target_node.id()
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
            document.compose_two_slot_sheet = has_sheet_binding;
            Ok(Some(LoadedPoseDocument { pose_id, document }))
        })
        .await
    }
}

fn validate_adoption_targets(
    scene: &PoseScene,
    target_image_node: Option<&project_model::NodeKey>,
    snapshot: &crate::SemanticSnapshot,
) -> Result<(), AppError> {
    if let Some(target_node) = target_image_node {
        let row = snapshot
            .core()
            .row_in_scope(target_node.scope(), target_node.id().as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        if row.category() != project_model::SymbolCategory::GenerationNode
            || row.root() != target_node.id()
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

fn validate_model_bindings(
    handle: &AppHandle,
    snapshot: &crate::SemanticSnapshot,
    node: &project_model::NodeKey,
    inputs: &[project_model::InputBinding],
) -> Result<(), AppError> {
    let Some(provider) = handle.0.ports.semantic_media_provider().cloned() else {
        return Ok(());
    };
    let row = snapshot
        .core()
        .row_in_scope(node.scope(), node.id().as_str())
        .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
    let Some(kind) = row.generation_kind() else {
        return Ok(());
    };
    let Some(task) = model_task(kind) else {
        return Ok(());
    };
    let parameters = row.generation_params();
    let explicit_provider = parameters.and_then(|parameters| parameters.provider());
    let explicit_model = parameters.and_then(|parameters| parameters.model());
    if explicit_provider.is_some() != explicit_model.is_some() {
        return Err(app_error("project_model.model_unavailable"));
    }
    let defaults = snapshot.manifest().model_defaults().get(task);
    let provider_id = explicit_provider
        .map(str::to_owned)
        .or_else(|| defaults.map(|selection| selection.provider().to_owned()));
    let model = explicit_model
        .map(str::to_owned)
        .or_else(|| defaults.map(|selection| selection.model().to_owned()));
    let (Some(provider_id), Some(model)) = (provider_id, model) else {
        return Ok(());
    };
    let descriptor = provider.descriptor();
    if descriptor.id != provider_id || !descriptor.models.iter().any(|entry| entry.id == model) {
        return Err(app_error("project_model.model_unavailable"));
    }
    let Some(schema) = provider.parameter_schema(&model) else {
        return Err(app_error("project_model.model_unavailable"));
    };
    validate_bindings_against_schema(&schema, inputs)
}

fn model_task(kind: project_model::GenerationKind) -> Option<project_model::ModelTask> {
    match kind {
        project_model::GenerationKind::Image => Some(project_model::ModelTask::Image),
        project_model::GenerationKind::Video => Some(project_model::ModelTask::Video),
        project_model::GenerationKind::Audio => Some(project_model::ModelTask::Audio),
        project_model::GenerationKind::Text => Some(project_model::ModelTask::Text),
        _ => None,
    }
}

fn validate_bindings_against_schema(
    schema: &ModelParameterSchema,
    inputs: &[project_model::InputBinding],
) -> Result<(), AppError> {
    let mut image_capacity = 0u16;
    for spec in &schema.input_roles {
        if spec.media_type.or_else(|| spec.role.expected_media_type())
            == Some(providers::MediaType::Image)
        {
            image_capacity = image_capacity.saturating_add(spec.maximum);
        }
    }
    let mut image_count = 0u16;
    let mut role_counts = BTreeMap::<&str, u16>::new();
    for binding in inputs {
        let Some(role) = project_model::InputRole::parse(binding.role()) else {
            continue;
        };
        if role.media_type() != Some(project_model::MediaType::Image) {
            continue;
        }
        let Some(spec) = schema
            .input_roles
            .iter()
            .find(|spec| spec.role.as_str() == role.as_str())
        else {
            return Err(app_error("project_model.ref.slot_unavailable"));
        };
        let count = role_counts.entry(role.as_str()).or_default();
        *count = count.saturating_add(1);
        if *count > spec.maximum {
            return Err(app_error("project_model.ref.slot_unavailable"));
        }
        image_count = image_count.saturating_add(1);
    }
    if image_count > image_capacity {
        return Err(app_error("project_model.ref.slot_unavailable"));
    }
    Ok(())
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
                logging::warn!(reason = %error.code(), "app.pose_studio_character_reference_skipped");
                continue;
            }
        };
        let resolved = match project_model::resolve(snapshot.core(), &target) {
            Ok(resolved) => resolved,
            Err(error) => {
                logging::warn!(reason = %error.code(), "app.pose_studio_character_reference_skipped");
                continue;
            }
        };
        let Some(media) = resolved.media() else {
            logging::warn!("app.pose_sheet_character_portrait_missing");
            continue;
        };
        let media_path = WorkspacePath::parse(media.path())?;
        match workspace.read(&media_path, cancel).await {
            Ok(content) => {
                let (bytes, _revision) = content.into_parts();
                loaded.push((bytes, subject.color_rgb, index + 1));
            }
            Err(workspace::WorkspaceError::NotFound) => {
                logging::warn!("app.pose_sheet_character_portrait_not_found");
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
