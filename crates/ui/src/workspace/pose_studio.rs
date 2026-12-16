use std::sync::Arc;

use app::{
    AppError, AppHandle, CancellationToken, CompiledPosePrompt, ContactPin, ContactPinTarget,
    DepthPlacement, HorizontalPlacement, JointDragTarget, MAX_POSE_SUBJECTS, OrbitCamera,
    PhysicsSolveReport, PoseAdoptionReceipt, PoseAdoptionRequest, PoseDragOutcome,
    PoseInteractionProjection, PosePreset, PoseRenderChannel, PoseScene, PoseStudioDocument,
    PoseSubject, PreviewFrame, PreviewQuality, PreviewSize, ProjectedGizmoAxes, SceneVec2,
    SceneVec3, SkeletonJoint, SymbolId, palette_entry_for_index,
};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Size as ComponentSize;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use image::RgbaImage;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    InlineAlert, SegmentedControl, SegmentedItem, SelectTrigger, StatusBadge, StatusTone, ToggleChip,
    ToggleGroup, action_button, check_menu_item, typography,
};
use crate::motion::POSE_PREVIEW_SETTLE;

const INTERACTIVE_VIEWPORT_WIDTH: u32 = 480;
const INTERACTIVE_VIEWPORT_HEIGHT: u32 = 360;
const EXPORT_WIDTH: u32 = 1024;
const EXPORT_HEIGHT: u32 = 1024;
const JOINT_DOT_SIZE: f32 = 12.0;
const GIZMO_AXIS_LENGTH: f32 = 0.22;

pub struct PoseStudioState {
    scene: PoseScene,
    camera: OrbitCamera,
    channel: PoseRenderChannel,
    selected_subject_id: String,
    selected_joint: SkeletonJoint,
    compose_two_slot_sheet: bool,
    last_solve_report: PhysicsSolveReport,
    latest_projection: PoseInteractionProjection,
    latest_gizmo: Option<ProjectedGizmoAxes>,
    latest_prompt: Option<CompiledPosePrompt>,
    latest_render: Option<Arc<RenderImage>>,
    latest_sequence: u64,
    dragging_joint: bool,
    orbiting_camera: bool,
    last_pointer: Option<Point<Pixels>>,
}

impl Default for PoseStudioState {
    fn default() -> Self {
        let scene = PoseScene::dual_default();
        let selected_subject_id = scene
            .subjects
            .first()
            .map(|subject| subject.subject_id.clone())
            .unwrap_or_else(|| String::from("subject_1"));
        Self {
            scene,
            camera: OrbitCamera::default(),
            channel: PoseRenderChannel::Mannequin,
            selected_subject_id,
            selected_joint: SkeletonJoint::HandRight,
            compose_two_slot_sheet: false,
            last_solve_report: PhysicsSolveReport::default(),
            latest_projection: PoseInteractionProjection::default(),
            latest_gizmo: None,
            latest_prompt: None,
            latest_render: None,
            latest_sequence: 0,
            dragging_joint: false,
            orbiting_camera: false,
            last_pointer: None,
        }
    }
}

impl PoseStudioState {
    pub fn scene(&self) -> &PoseScene {
        &self.scene
    }

    pub fn camera(&self) -> OrbitCamera {
        self.camera
    }

    pub fn channel(&self) -> PoseRenderChannel {
        self.channel
    }

    pub fn set_channel(&mut self, channel: PoseRenderChannel) {
        self.channel = channel;
    }

    pub fn selected_subject_id(&self) -> &str {
        &self.selected_subject_id
    }

    pub fn selected_joint(&self) -> SkeletonJoint {
        self.selected_joint
    }

    pub fn latest_projection(&self) -> &PoseInteractionProjection {
        &self.latest_projection
    }

    pub fn latest_gizmo(&self) -> Option<ProjectedGizmoAxes> {
        self.latest_gizmo.clone()
    }

    pub fn latest_prompt(&self) -> Option<&CompiledPosePrompt> {
        self.latest_prompt.as_ref()
    }

    pub fn latest_render(&self) -> Option<Arc<RenderImage>> {
        self.latest_render.clone()
    }

    pub fn solve_report(&self) -> PhysicsSolveReport {
        self.last_solve_report
    }

    pub fn compose_two_slot_sheet(&self) -> bool {
        self.compose_two_slot_sheet
    }

    pub fn anatomical_limits(&self) -> bool {
        self.scene.anatomical_limits
    }

    pub fn identity_badges(&self) -> bool {
        self.scene.show_identity_badges
    }

    pub fn set_gizmo(&mut self, gizmo: Option<ProjectedGizmoAxes>) {
        self.latest_gizmo = gizmo;
    }

    pub fn load_document(&mut self, document: PoseStudioDocument) {
        self.scene = document.scene;
        self.camera = document.camera;
        self.compose_two_slot_sheet = document.compose_two_slot_sheet;
        let still_exists = self
            .scene
            .subjects
            .iter()
            .any(|subject| subject.subject_id == self.selected_subject_id);
        if !still_exists && let Some(first) = self.scene.subjects.first() {
            self.selected_subject_id = first.subject_id.clone();
        }
        self.latest_gizmo = None;
    }

    pub fn is_joint_pinned(&self, subject_id: &str, joint: SkeletonJoint) -> bool {
        self.scene
            .subjects
            .iter()
            .find(|subject| subject.subject_id == subject_id)
            .is_some_and(|subject| subject.pins.iter().any(|pin| pin.joint == joint))
    }

    pub fn selected_joint_pinned(&self) -> bool {
        self.is_joint_pinned(&self.selected_subject_id, self.selected_joint)
    }

    pub fn active_pin_count(&self) -> usize {
        self.scene
            .subjects
            .iter()
            .map(|subject| subject.pins.len())
            .sum()
    }

    pub fn pin_selected_joint_to_ground(&mut self) -> bool {
        let Some(subject) = self
            .scene
            .subjects
            .iter_mut()
            .find(|candidate| candidate.subject_id == self.selected_subject_id)
        else {
            return false;
        };
        subject.pins.retain(|pin| pin.joint != self.selected_joint);
        subject.pins.push(ContactPin::new(
            self.selected_joint,
            ContactPinTarget::GroundPlane,
            0.95,
        ));
        true
    }

    pub fn pin_selected_joint_to_partner(&mut self) -> bool {
        if self.scene.subjects.len() < 2 {
            return false;
        }
        let Some(selected_index) = self
            .scene
            .subjects
            .iter()
            .position(|candidate| candidate.subject_id == self.selected_subject_id)
        else {
            return false;
        };
        let partner_index = (selected_index + 1) % self.scene.subjects.len();
        let partner_id = self.scene.subjects[partner_index].subject_id.clone();
        let target_joint = mirrored_partner_joint(self.selected_joint);
        let selected_pos = self.scene.subjects[selected_index].joint_position(self.selected_joint);
        let partner_pos = self.scene.subjects[partner_index].joint_position(target_joint);
        let separation =
            (selected_pos - partner_pos).normalize_or(SceneVec3::new(-1.0, 0.0, 0.0)) * 0.06;
        let Some(subject) = self.scene.subjects.get_mut(selected_index) else {
            return false;
        };
        subject.pins.retain(|pin| pin.joint != self.selected_joint);
        subject.pins.push(ContactPin::new(
            self.selected_joint,
            ContactPinTarget::SubjectJoint {
                target_subject_id: partner_id,
                target_joint,
                offset: separation,
            },
            0.92,
        ));
        true
    }

    pub fn clear_selected_joint_pin(&mut self) -> bool {
        let Some(subject) = self
            .scene
            .subjects
            .iter_mut()
            .find(|candidate| candidate.subject_id == self.selected_subject_id)
        else {
            return false;
        };
        let before = subject.pins.len();
        subject.pins.retain(|pin| pin.joint != self.selected_joint);
        subject.pins.len() != before
    }

    pub fn apply_preset(&mut self, preset: PosePreset) {
        self.scene = PoseScene::from_preset(preset);
        if let Some(first) = self.scene.subjects.first() {
            self.selected_subject_id = first.subject_id.clone();
        }
        self.latest_gizmo = None;
    }

    pub fn add_subject(&mut self) -> bool {
        if self.scene.subjects.len() >= MAX_POSE_SUBJECTS {
            return false;
        }
        let index = self.scene.subjects.len();
        let offset_x = match index {
            0 => 0.0,
            1 => 0.45,
            2 => -0.75,
            _ => 0.85,
        };
        let next_number = (1usize..)
            .find(|candidate| {
                let id = format!("subject_{candidate}");
                !self
                    .scene
                    .subjects
                    .iter()
                    .any(|subject| subject.subject_id == id)
            })
            .unwrap_or(index + 1);
        let subject_id = format!("subject_{next_number}");
        let subject = PoseSubject::standing(
            subject_id.clone(),
            index,
            SceneVec3::new(offset_x, 0.0, 0.0),
        );
        self.scene.subjects.push(subject);
        self.selected_subject_id = subject_id;
        true
    }

    pub fn remove_selected_subject(&mut self) -> bool {
        if self.scene.subjects.len() <= 1 {
            return false;
        }
        let removed_id = self.selected_subject_id.clone();
        self.scene
            .subjects
            .retain(|subject| subject.subject_id != removed_id);
        for (index, subject) in self.scene.subjects.iter_mut().enumerate() {
            subject.pins.retain(|pin| {
                !matches!(
                    &pin.target,
                    app::ContactPinTarget::SubjectJoint {
                        target_subject_id,
                        ..
                    } if target_subject_id == &removed_id
                )
            });
            let palette = palette_entry_for_index(index);
            subject.color_rgb = palette.rgb;
            subject.color_name = palette.name.to_owned();
        }
        if let Some(first) = self.scene.subjects.first() {
            self.selected_subject_id = first.subject_id.clone();
        }
        true
    }

    pub fn bind_subject_entity(&mut self, subject_id: &str, entity_reference: Option<String>) {
        if let Some(subject) = self
            .scene
            .subjects
            .iter_mut()
            .find(|candidate| candidate.subject_id == subject_id)
        {
            subject.entity_reference = entity_reference;
        }
    }

    pub fn all_subjects_bound(&self) -> bool {
        self.scene
            .subjects
            .iter()
            .all(|subject| subject.entity_reference.is_some())
    }

    pub fn toggle_anatomical_limits(&mut self) {
        self.scene.anatomical_limits = !self.scene.anatomical_limits;
    }

    pub fn toggle_identity_badges(&mut self) {
        self.scene.show_identity_badges = !self.scene.show_identity_badges;
    }

    pub fn toggle_composite_sheet(&mut self) {
        self.compose_two_slot_sheet = !self.compose_two_slot_sheet;
    }

    pub fn select_joint(&mut self, subject_id: impl Into<String>, joint: SkeletonJoint) {
        self.selected_subject_id = subject_id.into();
        self.selected_joint = joint;
        self.latest_gizmo = None;
    }

    pub fn pick_joint_at(&mut self, cursor_x: f32, cursor_y: f32) -> bool {
        if let Some(hit) = self
            .latest_projection
            .pick_joint(SceneVec2::new(cursor_x, cursor_y), 14.0)
        {
            self.selected_subject_id = hit.subject_id.clone();
            self.selected_joint = hit.joint;
            return true;
        }
        false
    }

    pub fn drag_target_from_delta(
        &self,
        delta_screen_x: f32,
        delta_screen_y: f32,
    ) -> Option<JointDragTarget> {
        let current = self
            .scene
            .subjects
            .iter()
            .find(|subject| subject.subject_id == self.selected_subject_id)
            .map(|subject| subject.joint_position(self.selected_joint))?;
        let (right, up, _forward) = self.camera.basis();
        let scale = self.camera.distance() * 0.0022;
        let world_target =
            current + right * (delta_screen_x * scale) - up * (delta_screen_y * scale);
        Some(JointDragTarget::new(
            self.selected_subject_id.clone(),
            self.selected_joint,
            world_target,
            0.92,
        ))
    }

    pub fn drag_selected_joint(
        &mut self,
        app: &AppHandle,
        delta_screen_x: f32,
        delta_screen_y: f32,
    ) -> Result<(), AppError> {
        let viewport_size =
            PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT)
                .map_err(AppError::from)?;
        let Some(drag) = self.drag_target_from_delta(delta_screen_x, delta_screen_y) else {
            return Ok(());
        };
        let outcome =
            app.pose_drag_joint(self.scene.clone(), self.camera, viewport_size, Some(&drag))?;
        self.apply_solve_outcome(outcome);
        Ok(())
    }

    pub fn apply_solve_outcome(&mut self, outcome: PoseDragOutcome) {
        self.scene = outcome.scene;
        self.last_solve_report = outcome.report;
        self.latest_projection = outcome.projection;
    }

    pub fn orbit_camera_by(&mut self, delta_x: f32, delta_y: f32) {
        self.camera = self.camera.orbit_by(-delta_x * 0.45, delta_y * 0.35);
    }

    pub fn zoom_camera_by(&mut self, delta_scroll: f32) {
        self.camera = self.camera.zoom_by(-delta_scroll * 0.15);
    }

    fn replace_preview_output(
        &mut self,
        image: Arc<RenderImage>,
        projection: PoseInteractionProjection,
        prompt: CompiledPosePrompt,
        sequence: u64,
    ) -> Option<Arc<RenderImage>> {
        if sequence < self.latest_sequence {
            return None;
        }
        self.latest_sequence = sequence;
        self.latest_projection = projection;
        self.latest_prompt = Some(prompt);
        self.latest_render.replace(image)
    }

    fn take_latest_render(&mut self) -> Option<Arc<RenderImage>> {
        self.latest_render.take()
    }

    pub async fn refresh_preview(
        app: &AppHandle,
        scene: PoseScene,
        camera: OrbitCamera,
        quality: PreviewQuality,
        channel: PoseRenderChannel,
        use_composite_sheet: bool,
        cancel: CancellationToken,
    ) -> Result<app::PosePreviewOutput, AppError> {
        let size = PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT)
            .map_err(AppError::from)?;
        app.pose_render_preview(
            scene,
            camera,
            size,
            quality,
            channel,
            use_composite_sheet,
            cancel,
        )
        .await
    }

    pub async fn adopt_to_image_node(
        &self,
        app: &AppHandle,
        pose_id: SymbolId,
        display_name: String,
        target_image_node: Option<app::NodeKey>,
        bind_depth_control: bool,
        cancel: CancellationToken,
    ) -> Result<PoseAdoptionReceipt, AppError> {
        let export_size = PreviewSize::new(EXPORT_WIDTH, EXPORT_HEIGHT).map_err(AppError::from)?;
        let request = PoseAdoptionRequest::new(
            pose_id,
            display_name,
            self.scene.clone(),
            self.camera,
            export_size,
        )
        .with_depth_control(bind_depth_control)
        .with_composite_sheet(self.compose_two_slot_sheet);
        let request = match target_image_node {
            Some(node) => request.with_target_image_node(node),
            None => request,
        };
        app.pose_adopt_to_image_node(request, cancel).await
    }

    pub fn begin_drag(&mut self, position: Point<Pixels>, secondary_button: bool) {
        self.last_pointer = Some(position);
        if secondary_button {
            self.orbiting_camera = true;
            self.dragging_joint = false;
        } else {
            self.dragging_joint = true;
            self.orbiting_camera = false;
        }
    }

    pub fn end_drag(&mut self) {
        self.dragging_joint = false;
        self.orbiting_camera = false;
        self.last_pointer = None;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging_joint || self.orbiting_camera
    }

    pub fn is_dragging_joint(&self) -> bool {
        self.dragging_joint
    }

    pub fn is_orbiting(&self) -> bool {
        self.orbiting_camera
    }

    pub fn pointer_delta(&mut self, position: Point<Pixels>) -> (f32, f32) {
        let previous = self.last_pointer.replace(position);
        let Some(previous) = previous else {
            return (0.0, 0.0);
        };
        (
            (position.x - previous.x).as_f32(),
            (position.y - previous.y).as_f32(),
        )
    }
}

pub struct PoseStudioPanel {
    app: AppHandle,
    target_node: app::NodeKey,
    state: PoseStudioState,
    load_task: Option<Task<()>>,
    load_sequence: u64,
    preview_task: Option<Task<()>>,
    preview_cancel: CancellationToken,
    preview_in_flight: bool,
    queued_preview: Option<PreviewQuality>,
    drag_task: Option<Task<()>>,
    settle_task: Option<Task<()>>,
    drag_sequence: u64,
    applied_drag_sequence: u64,
    pending_drag_delta: (f32, f32),
    saving: bool,
    error: Option<SharedString>,
    adopted_pose: Option<SymbolId>,
    focus_handle: FocusHandle,
    _release_subscription: Subscription,
}

impl PoseStudioPanel {
    pub fn new(app: AppHandle, target_node: app::NodeKey, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let release_subscription = cx.on_release(|panel, cx| {
            panel.shutdown(cx);
        });
        let mut panel = Self {
            app,
            target_node,
            state: PoseStudioState::default(),
            load_task: None,
            load_sequence: 0,
            preview_task: None,
            preview_cancel: CancellationToken::new(),
            preview_in_flight: false,
            queued_preview: None,
            drag_task: None,
            settle_task: None,
            drag_sequence: 0,
            applied_drag_sequence: 0,
            pending_drag_delta: (0.0, 0.0),
            saving: false,
            error: None,
            adopted_pose: None,
            focus_handle,
            _release_subscription: release_subscription,
        };
        panel.bind_unbound_characters();
        panel
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.cancel_load();
        let sequence = self.load_sequence;
        let handle = self.app.clone();
        let target_node = self.target_node.clone();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = handle
                .pose_load_for_image_node(target_node, CancellationToken::new())
                .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.load_sequence != sequence {
                    return;
                }
                panel.load_task = None;
                match result {
                    Ok(Some(loaded)) => {
                        panel.state.load_document(loaded.document().clone());
                        panel.adopted_pose = Some(loaded.pose_id().clone());
                        panel.bind_unbound_characters();
                        panel.refresh_gizmo();
                    }
                    Ok(None) => {}
                    Err(error) if error.code().as_str() == "scene.cancelled" => {}
                    Err(error) => {
                        logging::warn!(reason = %error.code(), "pose studio reload failed");
                        panel.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                panel.request_preview(PreviewQuality::Final, cx);
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "pose studio load update failed");
            }
        }));
    }

    fn cancel_load(&mut self) {
        self.load_sequence = self.load_sequence.saturating_add(1);
        self.load_task = None;
    }

    pub fn shutdown(&mut self, cx: &mut App) {
        self.cancel_load();
        self.preview_cancel.cancel();
        self.preview_task = None;
        self.preview_in_flight = false;
        self.queued_preview = None;
        self.settle_task = None;
        self.drag_task = None;
        self.state.end_drag();
        if let Some(image) = self.state.take_latest_render() {
            cx.drop_image(image, None);
        }
    }

    pub fn resume_preview(&mut self, cx: &mut Context<Self>) {
        if self.state.latest_render().is_none() {
            self.request_preview(PreviewQuality::Final, cx);
        }
        cx.notify();
    }

    pub fn target_node(&self) -> &app::NodeKey {
        &self.target_node
    }

    pub(crate) fn snapshot_ready(&self) -> bool {
        self.load_task.is_none() && !self.preview_in_flight && self.state.latest_render().is_some()
    }

    fn character_choices(&self) -> Vec<(String, String)> {
        let Ok(snapshot) = self.app.semantic_snapshot() else {
            return Vec::new();
        };
        let mut choices = snapshot
            .symbols()
            .filter(|row| {
                row.root().as_str() == row.address()
                    && row
                        .entity_kind()
                        .is_some_and(|kind| kind.as_str() == "character")
            })
            .map(|row| {
                (
                    row.root().as_str().to_owned(),
                    row.display_name().to_owned(),
                )
            })
            .collect::<Vec<_>>();
        choices.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
        choices
    }

    fn invalidate_drag_tasks(&mut self) {
        self.cancel_load();
        self.drag_sequence = self.drag_sequence.saturating_add(1);
        self.pending_drag_delta = (0.0, 0.0);
        self.drag_task = None;
        self.state.end_drag();
    }

    fn bind_unbound_characters(&mut self) {
        let choices = self.character_choices();
        let mut used = self
            .state
            .scene()
            .subjects
            .iter()
            .filter_map(|subject| {
                subject
                    .entity_reference
                    .as_deref()
                    .map(|reference| normalize_character_reference(reference).to_owned())
            })
            .collect::<Vec<_>>();
        let unbound = self
            .state
            .scene()
            .subjects
            .iter()
            .filter(|subject| subject.entity_reference.is_none())
            .map(|subject| subject.subject_id.clone())
            .collect::<Vec<_>>();
        for subject_id in unbound {
            let Some((reference, _name)) = choices
                .iter()
                .find(|(reference, _)| !used.iter().any(|used| used == reference))
                .cloned()
            else {
                break;
            };
            used.push(reference.clone());
            self.state.bind_subject_entity(&subject_id, Some(reference));
        }
    }

    fn apply_preset(&mut self, preset: PosePreset, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        self.state.apply_preset(preset);
        self.bind_unbound_characters();
        self.request_preview(PreviewQuality::Final, cx);
        cx.notify();
    }

    fn add_subject(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        if self.state.add_subject() {
            self.bind_unbound_characters();
            self.request_preview(PreviewQuality::Final, cx);
            cx.notify();
        }
    }

    fn remove_subject(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        if self.state.remove_selected_subject() {
            self.request_preview(PreviewQuality::Final, cx);
            cx.notify();
        }
    }

    fn select_channel(&mut self, channel: PoseRenderChannel, cx: &mut Context<Self>) {
        self.cancel_load();
        self.state.set_channel(channel);
        self.request_preview(PreviewQuality::Final, cx);
        cx.notify();
    }

    fn toggle_anatomical_limits(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        self.state.toggle_anatomical_limits();
        self.request_preview(PreviewQuality::Final, cx);
        cx.notify();
    }

    fn toggle_identity_badges(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        self.state.toggle_identity_badges();
        self.request_preview(PreviewQuality::Final, cx);
        cx.notify();
    }

    fn toggle_composite_sheet(&mut self, cx: &mut Context<Self>) {
        self.cancel_load();
        self.state.toggle_composite_sheet();
        self.request_preview(PreviewQuality::Final, cx);
        cx.notify();
    }

    fn settle_physics(&mut self, cx: &mut Context<Self>) {
        let Ok(viewport) =
            PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT)
        else {
            return;
        };
        self.drag_sequence = self.drag_sequence.saturating_add(1);
        let sequence = self.drag_sequence;
        let handle = self.app.clone();
        let scene = self.state.scene().clone();
        let camera = self.state.camera();
        self.drag_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(
                    async move { handle.pose_drag_joint(scene, camera, viewport, None) },
                )
                .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.drag_task = None;
                if sequence == panel.drag_sequence {
                    match result {
                        Ok(outcome) => {
                            panel.applied_drag_sequence = sequence;
                            panel.state.apply_solve_outcome(outcome);
                            panel.refresh_gizmo();
                            panel.request_preview(PreviewQuality::Final, cx);
                            panel.error = None;
                        }
                        Err(error) => {
                            panel.error = Some(crate::i18n::localize_error(&error).message.into());
                        }
                    }
                }
                if panel.pending_drag_delta.0.abs() > f32::EPSILON
                    || panel.pending_drag_delta.1.abs() > f32::EPSILON
                {
                    panel.flush_joint_drag(cx);
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "pose studio settle update failed");
            }
        }));
    }

    fn pin_to_ground(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        if self.state.pin_selected_joint_to_ground() {
            self.settle_physics(cx);
            cx.notify();
        }
    }

    fn pin_to_partner(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        if self.state.pin_selected_joint_to_partner() {
            self.settle_physics(cx);
            cx.notify();
        }
    }

    fn clear_joint_pin(&mut self, cx: &mut Context<Self>) {
        self.invalidate_drag_tasks();
        if self.state.clear_selected_joint_pin() {
            self.settle_physics(cx);
            cx.notify();
        }
    }

    fn request_preview(&mut self, quality: PreviewQuality, cx: &mut Context<Self>) {
        if self.preview_in_flight {
            self.queued_preview = Some(match (self.queued_preview, quality) {
                (Some(PreviewQuality::Final), _) | (_, PreviewQuality::Final) => {
                    PreviewQuality::Final
                }
                _ => PreviewQuality::Interactive,
            });
            return;
        }
        let Ok(viewport) =
            PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT)
        else {
            return;
        };
        self.preview_in_flight = true;
        self.preview_task = None;
        self.preview_cancel.cancel();
        let cancel = CancellationToken::new();
        self.preview_cancel = cancel.clone();
        let handle = self.app.clone();
        let scene = self.state.scene().clone();
        let camera = self.state.camera();
        let channel = self.state.channel();
        let compose_two_slot_sheet = self.state.compose_two_slot_sheet();
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let result = handle
                .pose_render_preview(
                    scene,
                    camera,
                    viewport,
                    quality,
                    channel,
                    compose_two_slot_sheet,
                    cancel.clone(),
                )
                .await;
            let image = match &result {
                Ok(output) if !output.superseded => {
                    let frame = output.frame.clone();
                    cx.background_spawn(async move { preview_frame_to_render_image(&frame) })
                        .await
                }
                Ok(_) | Err(_) => None,
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.preview_in_flight = false;
                panel.preview_task = None;
                if cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok(output) => {
                        if output.superseded {
                            panel.queued_preview.get_or_insert(quality);
                        } else if let Some(image) = image {
                            if let Some(previous) = panel.state.replace_preview_output(
                                image,
                                output.projection,
                                output.compiled_prompt,
                                output.sequence,
                            ) {
                                cx.drop_image(previous, None);
                            }
                            panel.refresh_gizmo();
                            panel.error = None;
                        } else {
                            panel.error = Some(
                                crate::i18n::localize_code(
                                    "scene.invalid_image",
                                    &serde_json::Map::new(),
                                )
                                .into(),
                            );
                        }
                    }
                    Err(error) if error.code().as_str() == "scene.cancelled" => {}
                    Err(error) => {
                        panel.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                if let Some(quality) = panel.queued_preview.take() {
                    panel.request_preview(quality, cx);
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "pose studio preview update failed");
            }
        }));
    }

    fn queue_joint_drag(&mut self, delta_x: f32, delta_y: f32, cx: &mut Context<Self>) {
        self.pending_drag_delta.0 += delta_x;
        self.pending_drag_delta.1 += delta_y;
        if self.drag_task.is_none() {
            self.flush_joint_drag(cx);
        }
    }

    fn flush_joint_drag(&mut self, cx: &mut Context<Self>) {
        let (delta_x, delta_y) = self.pending_drag_delta;
        if delta_x.abs() <= f32::EPSILON && delta_y.abs() <= f32::EPSILON {
            return;
        }
        self.pending_drag_delta = (0.0, 0.0);
        let Some(drag) = self.state.drag_target_from_delta(delta_x, delta_y) else {
            return;
        };
        let Ok(viewport) =
            PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT)
        else {
            return;
        };
        self.drag_sequence = self.drag_sequence.saturating_add(1);
        let sequence = self.drag_sequence;
        let handle = self.app.clone();
        let scene = self.state.scene().clone();
        let camera = self.state.camera();
        self.drag_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    handle.pose_drag_joint(scene, camera, viewport, Some(&drag))
                })
                .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.drag_task = None;
                if sequence == panel.drag_sequence {
                    match result {
                        Ok(outcome) => {
                            panel.applied_drag_sequence = sequence;
                            panel.state.apply_solve_outcome(outcome);
                            panel.refresh_gizmo();
                            let quality = if panel.state.is_dragging() {
                                PreviewQuality::Interactive
                            } else {
                                PreviewQuality::Final
                            };
                            panel.request_preview(quality, cx);
                            panel.error = None;
                        }
                        Err(error) => {
                            panel.error = Some(crate::i18n::localize_error(&error).message.into());
                        }
                    }
                }
                if panel.pending_drag_delta.0.abs() > f32::EPSILON
                    || panel.pending_drag_delta.1.abs() > f32::EPSILON
                {
                    panel.flush_joint_drag(cx);
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "pose studio drag update failed");
            }
        }));
    }

    fn refresh_gizmo(&mut self) {
        let viewport =
            match PreviewSize::new(INTERACTIVE_VIEWPORT_WIDTH, INTERACTIVE_VIEWPORT_HEIGHT) {
                Ok(viewport) => viewport,
                Err(error) => {
                    self.error = Some(
                        crate::i18n::localize_error(&AppError::from(error))
                            .message
                            .into(),
                    );
                    return;
                }
            };
        let result = self.app.pose_project_gizmo(
            self.state.scene(),
            self.state.camera(),
            viewport,
            self.state.selected_subject_id(),
            self.state.selected_joint(),
            GIZMO_AXIS_LENGTH,
        );
        match result {
            Ok(gizmo) => self.state.set_gizmo(gizmo),
            Err(error) => {
                self.error = Some(crate::i18n::localize_error(&error).message.into());
            }
        }
    }

    fn on_joint_down(
        &mut self,
        subject_id: String,
        joint: SkeletonJoint,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_load();
        self.state.select_joint(subject_id, joint);
        self.state.begin_drag(event.position, false);
        self.pending_drag_delta = (0.0, 0.0);
        self.refresh_gizmo();
        cx.notify();
    }

    fn on_orbit_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_load();
        self.state.begin_drag(event.position, true);
        cx.notify();
    }

    fn on_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.is_dragging() {
            return;
        }
        let (delta_x, delta_y) = self.state.pointer_delta(event.position);
        if self.state.is_orbiting() {
            self.state.orbit_camera_by(delta_x, delta_y);
            self.request_preview(PreviewQuality::Interactive, cx);
            cx.notify();
        } else if self.state.is_dragging_joint() {
            self.queue_joint_drag(delta_x, delta_y, cx);
        }
    }

    fn on_pointer_up(&mut self, cx: &mut Context<Self>) {
        if !self.state.is_dragging() {
            return;
        }
        self.state.end_drag();
        if self.drag_task.is_none() {
            self.flush_joint_drag(cx);
        }
        if self.drag_task.is_none() {
            self.request_preview(PreviewQuality::Final, cx);
        }
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let theme = cx.global::<AppTheme>();
        let line_height = theme
            .style
            .typography(TypographyRole::Body, theme.style.default_size)
            .line_height;
        let delta = event.delta.pixel_delta(line_height).y.as_f32();
        if delta.abs() <= f32::EPSILON {
            return;
        }
        self.cancel_load();
        self.state.zoom_camera_by(delta / 32.0);
        self.request_preview(PreviewQuality::Interactive, cx);
        self.settle_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POSE_PREVIEW_SETTLE).await;
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.request_preview(PreviewQuality::Final, cx);
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "pose studio preview settle failed");
            }
        }));
        cx.notify();
    }

    fn resolved_adoption_pose_id(&self) -> Result<SymbolId, SharedString> {
        if let Some(existing) = &self.adopted_pose {
            return Ok(existing.clone());
        }
        let pose_id_text = format!("{}_pose", self.target_node.id().as_str());
        SymbolId::parse(&pose_id_text).map_err(|error| {
            crate::i18n::localize_code(error.code().as_str(), &serde_json::Map::new()).into()
        })
    }

    fn adopt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.cancel_load();
        let pose_id = match self.resolved_adoption_pose_id() {
            Ok(pose_id) => pose_id,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let display_name =
            t!("pose.studio.display_name", node = self.target_node.id().as_str()).into_owned();
        self.saving = true;
        self.error = None;
        cx.notify();
        let handle = self.app.clone();
        let scene = self.state.scene().clone();
        let camera = self.state.camera();
        let compose_two_slot_sheet = self.state.compose_two_slot_sheet();
        let effective_sheet = compose_two_slot_sheet && scene.subjects.len() > 1;
        let target_node = self.target_node.clone();
        cx.spawn_in(window, async move |this, cx| {
            let export_size = match PreviewSize::new(EXPORT_WIDTH, EXPORT_HEIGHT) {
                Ok(size) => size,
                Err(error) => {
                    if let Err(update_error) = this.update_in(cx, |panel, _window, cx| {
                        panel.saving = false;
                        panel.error = Some(
                            crate::i18n::localize_error(&AppError::from(error))
                                .message
                                .into(),
                        );
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update_error, "pose studio adopt update failed");
                    }
                    return;
                }
            };
            let request =
                PoseAdoptionRequest::new(pose_id.clone(), display_name, scene, camera, export_size)
                    .with_target_image_node(target_node)
                    .with_depth_control(!effective_sheet)
                    .with_composite_sheet(compose_two_slot_sheet);
            let result = handle
                .pose_adopt_to_image_node(request, CancellationToken::new())
                .await;
            if let Err(update_error) = this.update_in(cx, |panel, _window, cx| {
                panel.saving = false;
                match result {
                    Ok(receipt) => {
                        panel.adopted_pose = Some(receipt.pose_id().clone());
                        panel.error = None;
                    }
                    Err(error) => {
                        panel.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?update_error, "pose studio adopt update failed");
            }
        })
        .detach();
    }

    fn viewport(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let media_radius = (theme.style.radius.md - theme.style.border.width).max(px(0.));
        let projection = self.state.latest_projection();
        let viewport_width = projection.viewport_width.max(1) as f32;
        let viewport_height = projection.viewport_height.max(1) as f32;
        let selected_subject = self.state.selected_subject_id().to_owned();
        let selected_joint = self.state.selected_joint();
        let colors = self
            .state
            .scene()
            .subjects
            .iter()
            .map(|subject| (subject.subject_id.clone(), subject_color(subject.color_rgb)))
            .collect::<std::collections::BTreeMap<_, _>>();
        let dots = projection
            .joints
            .iter()
            .filter(|joint| joint.visible)
            .map(|joint| {
                let subject_id = joint.subject_id.clone();
                let joint_kind = joint.joint;
                let selected = subject_id == selected_subject && joint_kind == selected_joint;
                let pinned = self.state.is_joint_pinned(&subject_id, joint_kind);
                let fill = colors
                    .get(&subject_id)
                    .copied()
                    .unwrap_or_else(|| theme.colors.accent.default.into());
                let left = relative(joint.screen_position.x / viewport_width);
                let top = relative(joint.screen_position.y / viewport_height);
                let diameter = if selected {
                    JOINT_DOT_SIZE + 4.0
                } else {
                    JOINT_DOT_SIZE
                };
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .ml(px(-diameter / 2.0))
                    .mt(px(-diameter / 2.0))
                    .w(px(diameter))
                    .h(px(diameter))
                    .rounded_full()
                    .bg(fill)
                    .when(pinned, |dot| {
                        dot.border_2().border_color(theme.colors.status.warning)
                    })
                    .when(!pinned, |dot| {
                        dot.border_1().border_color(if selected {
                            theme.colors.accent.text
                        } else {
                            theme.colors.text.on_accent
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |panel, event, window, cx| {
                            panel.on_joint_down(subject_id.clone(), joint_kind, event, window, cx);
                        }),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let gizmo = self.state.latest_gizmo().map(|axes| {
            let axis_colors = [
                (axes.origin, axes.axis_x_end, theme.colors.status.danger),
                (axes.origin, axes.axis_y_end, theme.colors.status.success),
                (axes.origin, axes.axis_z_end, theme.colors.status.info),
            ];
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    for (start, end, color) in axis_colors {
                        let start = point(
                            bounds.origin.x
                                + px(start.x / viewport_width * bounds.size.width.as_f32()),
                            bounds.origin.y
                                + px(start.y / viewport_height * bounds.size.height.as_f32()),
                        );
                        let end = point(
                            bounds.origin.x
                                + px(end.x / viewport_width * bounds.size.width.as_f32()),
                            bounds.origin.y
                                + px(end.y / viewport_height * bounds.size.height.as_f32()),
                        );
                        let mut builder = PathBuilder::stroke(px(1.0));
                        builder.move_to(start);
                        builder.line_to(end);
                        if let Ok(path) = builder.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element()
        });
        let surface = div()
            .id("pose-studio-viewport")
            .relative()
            .w_full()
            .aspect_ratio(INTERACTIVE_VIEWPORT_WIDTH as f32 / INTERACTIVE_VIEWPORT_HEIGHT as f32)
            .overflow_hidden()
            .rounded(theme.style.radius.md)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .bg(theme.colors.surface.sunken)
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|panel, event, window, cx| {
                    panel.on_orbit_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|panel, event, window, cx| {
                panel.on_pointer_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|panel, _event, _window, cx| panel.on_pointer_up(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|panel, _event, _window, cx| panel.on_pointer_up(cx)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|panel, _event, _window, cx| panel.on_pointer_up(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|panel, _event, _window, cx| panel.on_pointer_up(cx)),
            )
            .on_scroll(cx.listener(|panel, event, _window, cx| {
                panel.on_scroll(event, cx);
            }));
        let surface = match self.state.latest_render() {
            Some(image) => surface.child(
                img(image)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(media_radius)
                    .object_fit(ObjectFit::Fill),
            ),
            None => surface.child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("pose.studio.preview_pending")),
                    ),
            ),
        };
        surface.children(gizmo).children(dots).into_any_element()
    }

    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let space = theme.style.space.clone();
        let can_add = self.state.scene().subjects.len() < MAX_POSE_SUBJECTS;
        let can_remove = self.state.scene().subjects.len() > 1;
        let presets_panel = cx.entity().downgrade();
        let channels = SegmentedControl::new("pose-studio-channel", self.state.channel())
            .item(
                SegmentedItem::text(
                    PoseRenderChannel::Mannequin,
                    t!("pose.studio.channel.mannequin"),
                )
                .id("pose-studio-channel-mannequin"),
            )
            .item(
                SegmentedItem::text(PoseRenderChannel::Depth, t!("pose.studio.channel.depth"))
                    .id("pose-studio-channel-depth"),
            )
            .item(
                SegmentedItem::text(
                    PoseRenderChannel::OpenPose,
                    t!("pose.studio.channel.openpose"),
                )
                .id("pose-studio-channel-openpose"),
            )
            .on_change(cx.listener(|panel, channel: &PoseRenderChannel, _, cx| {
                panel.select_channel(*channel, cx)
            }));
        let display_toggles = ToggleGroup::new()
            .child(
                ToggleChip::new(
                    "pose-studio-limits",
                    t!("pose.studio.anatomical_limits").to_string(),
                )
                .selected(self.state.anatomical_limits())
                .on_change(
                    cx.processor(|panel, _: bool, _, cx| panel.toggle_anatomical_limits(cx)),
                ),
            )
            .child(
                ToggleChip::new(
                    "pose-studio-badges",
                    t!("pose.studio.identity_badges").to_string(),
                )
                .selected(self.state.identity_badges())
                .on_change(cx.processor(|panel, _: bool, _, cx| panel.toggle_identity_badges(cx))),
            )
            .child(
                ToggleChip::new(
                    "pose-studio-sheet",
                    t!("pose.studio.composite_sheet").to_string(),
                )
                .selected(self.state.compose_two_slot_sheet())
                .on_change(cx.processor(|panel, _: bool, _, cx| panel.toggle_composite_sheet(cx))),
            );
        let pin_reason =
            (!self.state.selected_joint_pinned()).then(|| t!("pose.studio.no_pin").into_owned());
        v_flex()
            .w_full()
            .min_w_0()
            .gap(space.field_gap)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(pose_section_label("pose.studio.section.pose_and_render", cx))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                SelectTrigger::new("pose-studio-preset")
                                    .label(t!("pose.studio.preset"))
                                    .dropdown_menu(move |menu, _, cx| {
                                        PosePreset::ALL.into_iter().fold(
                                            menu,
                                            |menu, preset| {
                                                let panel = presets_panel.clone();
                                                menu.item(
                                                    check_menu_item(
                                                        crate::i18n::localize_key(&format!(
                                                            "pose.studio.preset.{}",
                                                            preset.as_str()
                                                        )),
                                                        false,
                                                        None,
                                                        cx,
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        if let Some(panel) = panel.upgrade() {
                                                            panel.update(cx, |panel, cx| {
                                                                panel.apply_preset(preset, cx);
                                                            });
                                                        }
                                                    }),
                                                )
                                            },
                                        )
                                    }),
                            )
                            .child(channels),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(pose_section_label("pose.studio.section.mannequins", cx))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                action_button("pose-studio-add", can_add, cx)
                                    .label(t!("pose.studio.add_subject"))
                                    .when(!can_add, |button| {
                                        button.tooltip(t!("pose.studio.subject_limit"))
                                    })
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.add_subject(cx)
                                    })),
                            )
                            .child(
                                action_button("pose-studio-remove", can_remove, cx)
                                    .ghost()
                                    .label(t!("pose.studio.remove_subject"))
                                    .when(!can_remove, |button| {
                                        button.tooltip(t!("pose.studio.one_subject"))
                                    })
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.remove_subject(cx)
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(pose_section_label("pose.studio.section.display", cx))
                    .child(display_toggles),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(pose_section_label("pose.studio.section.pins", cx))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                action_button("pose-studio-pin-ground", true, cx)
                                    .label(t!("pose.studio.pin_ground"))
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.pin_to_ground(cx);
                                    })),
                            )
                            .child(
                                action_button("pose-studio-pin-partner", can_remove, cx)
                                    .label(t!("pose.studio.pin_partner"))
                                    .when(!can_remove, |button| {
                                        button.tooltip(t!("pose.studio.needs_partner"))
                                    })
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.pin_to_partner(cx);
                                    })),
                            )
                            .child(
                                action_button("pose-studio-clear-pin", pin_reason.is_none(), cx)
                                    .ghost()
                                    .label(t!("pose.studio.clear_pin"))
                                    .when_some(pin_reason.clone(), |button, reason| {
                                        button.tooltip(reason)
                                    })
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.clear_joint_pin(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let size = theme.style.default_size;
        let subject_count = self.state.scene().subjects.len();
        let selected_joint = pose_joint_label(self.state.selected_joint());
        let pinned = self.state.selected_joint_pinned();
        let pin_status = if pinned {
            t!("pose.studio.selected_joint_pinned")
        } else {
            t!("pose.studio.selected_joint_unpinned")
        };
        let pin_count = self.state.active_pin_count();
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(space.control_gap)
            .child(StatusBadge::new(
                StatusTone::Neutral,
                t!(
                    "pose.studio.subject_count",
                    count = crate::format::integer(subject_count as i64),
                    limit = crate::format::integer(MAX_POSE_SUBJECTS as i64)
                ),
            ))
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(format!(
                        "{} · {}",
                        t!("pose.studio.selected_joint", joint = selected_joint),
                        pin_status
                    )),
            )
            .when(pin_count > 0, |row| {
                row.child(StatusBadge::new(
                    StatusTone::Warning,
                    t!(
                        "pose.studio.pin_count",
                        count = crate::format::integer(pin_count as i64)
                    ),
                ))
            })
            .into_any_element()
    }

    fn bindings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let choices = self.character_choices();
        let rows = self
            .state
            .scene()
            .subjects
            .iter()
            .enumerate()
            .map(|(index, subject)| {
                let subject_id = subject.subject_id.clone();
                let current = subject.entity_reference.clone();
                let label = current
                    .as_deref()
                    .map(|reference| character_name(&choices, reference))
                    .unwrap_or_else(|| t!("pose.studio.bind_character").into_owned());
                let panel = cx.entity().downgrade();
                let menu_choices = choices.clone();
                let menu_current = current.clone();
                let swatch = subject_color(subject.color_rgb);
                let button = SelectTrigger::new(SharedString::from(format!(
                    "pose-studio-bind-{subject_id}"
                )))
                .disabled(choices.is_empty())
                .label(label)
                .when(choices.is_empty(), |button| {
                    button.tooltip(t!("pose.studio.no_characters"))
                })
                .dropdown_menu(move |menu, _, cx| {
                    menu_choices.iter().fold(menu, |menu, (reference, name)| {
                        let panel = panel.clone();
                        let subject_id = subject_id.clone();
                        let reference_for_click = reference.clone();
                        menu.item(
                            check_menu_item(
                                name.clone(),
                                menu_current.as_deref().map(normalize_character_reference)
                                    == Some(reference.as_str()),
                                None,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        panel.invalidate_drag_tasks();
                                        panel.state.bind_subject_entity(
                                            &subject_id,
                                            Some(reference_for_click.clone()),
                                        );
                                        panel.refresh_gizmo();
                                        panel.request_preview(PreviewQuality::Final, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        )
                    })
                });
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(theme.style.size_metrics(ComponentSize::Small).icon)
                            .h(theme.style.size_metrics(ComponentSize::Small).icon)
                            .rounded_full()
                            .bg(swatch),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!(
                                "pose.studio.badge_number",
                                number = crate::format::integer(index as i64 + 1)
                            )),
                    )
                    .child(button)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                typography(
                    div().child(t!("pose.studio.mapping_header")),
                    TypographyRole::Eyebrow,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.text.secondary),
            )
            .children(rows)
            .into_any_element()
    }

    fn summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let report = self.state.solve_report();
        let solve_summary = t!(
            "pose.studio.solve_summary",
            iterations = crate::format::integer(report.iterations_run as i64),
            self_collisions = crate::format::integer(report.self_collisions_resolved as i64),
            cross_collisions =
                crate::format::integer(report.cross_subject_collisions_resolved as i64),
            environment_collisions =
                crate::format::integer(report.environment_collisions_resolved as i64)
        )
        .into_owned();
        let no_collisions = report.self_collisions_resolved == 0
            && report.cross_subject_collisions_resolved == 0
            && report.environment_collisions_resolved == 0;
        let mut rows = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .id("pose-studio-solver")
                    .child(StatusBadge::new(
                        StatusTone::Success,
                        t!("pose.studio.collisions_summary"),
                    ))
                    .when(no_collisions, |badge| {
                        let details = solve_summary.clone();
                        badge.tooltip(move |window, cx| {
                            Tooltip::new(details.clone()).build(window, cx)
                        })
                    }),
            );
        match self.state.latest_prompt() {
            Some(prompt) => {
                let choices = self.character_choices();
                for mapping in &prompt.mappings {
                    let horizontal = match mapping.horizontal {
                        HorizontalPlacement::Left => t!("pose.studio.position.left"),
                        HorizontalPlacement::Center => t!("pose.studio.position.center"),
                        HorizontalPlacement::Right => t!("pose.studio.position.right"),
                        _ => t!("pose.studio.position.center"),
                    };
                    let depth = match mapping.depth {
                        DepthPlacement::Foreground => t!("pose.studio.position.foreground"),
                        DepthPlacement::Midground => t!("pose.studio.position.midground"),
                        DepthPlacement::Background => t!("pose.studio.position.background"),
                        _ => t!("pose.studio.position.midground"),
                    };
                    let reference = mapping
                        .entity_reference
                        .as_deref()
                        .map(|reference| character_name(&choices, reference))
                        .unwrap_or_else(|| t!("pose.studio.unbound_character").into_owned());
                    let row = t!(
                        "pose.studio.mapping_row",
                        badge = crate::format::integer(mapping.badge_number as i64),
                        color = color_label(&mapping.color_name),
                        horizontal = horizontal,
                        depth = depth,
                        reference = reference
                    )
                    .into_owned();
                    rows = rows.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(row)),
                    );
                }
            }
            None => {
                rows = rows.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("pose.studio.mapping_pending")),
                );
            }
        }
        rows.when(!no_collisions, |rows| {
            rows.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(solve_summary),
            )
        })
        .into_any_element()
    }
}

impl Render for PoseStudioPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let adopt_reason = if self.saving || self.load_task.is_some() {
            Some(t!("pose.studio.busy").into_owned())
        } else if !self.state.all_subjects_bound() {
            Some(t!("pose.studio.bind_all").into_owned())
        } else {
            None
        };
        let adopt_button = action_button("pose-studio-adopt", adopt_reason.is_none(), cx)
            .primary()
            .label(t!("pose.studio.adopt_to_node"))
            .when_some(adopt_reason.clone(), |button, reason| {
                button.tooltip(reason)
            })
            .loading(self.saving)
            .on_click(cx.listener(|panel, _, window, cx| panel.adopt(window, cx)));
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(self.controls(cx))
            .child(self.status_bar(cx))
            .child(self.viewport(cx))
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("pose.studio.legend")),
            )
            .child(self.bindings(cx))
            .child(self.summary(cx))
            .when_some(self.error.clone(), |panel, error| {
                panel.child(InlineAlert::new("pose-studio-error", error).tone(StatusTone::Danger))
            })
            .when_some(self.adopted_pose.clone(), |panel, pose| {
                panel.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.status.success)
                        .child(t!("pose.studio.adopt_success", pose = pose.as_str())),
                )
            })
            .child(adopt_button)
            .when_some(adopt_reason, |panel, reason| {
                panel.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(reason),
                )
            })
            .into_any_element()
    }
}

fn pose_section_label(label_key: &str, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let label = t!(label_key).into_owned();
    typography(
        div().child(label),
        TypographyRole::Eyebrow,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.secondary)
    .into_any_element()
}

fn pose_joint_label(joint: SkeletonJoint) -> String {
    match joint {
        SkeletonJoint::Pelvis => t!("pose.studio.joint.pelvis"),
        SkeletonJoint::Spine => t!("pose.studio.joint.spine"),
        SkeletonJoint::Chest => t!("pose.studio.joint.chest"),
        SkeletonJoint::Neck => t!("pose.studio.joint.neck"),
        SkeletonJoint::Head => t!("pose.studio.joint.head"),
        SkeletonJoint::ShoulderLeft => t!("pose.studio.joint.shoulder_left"),
        SkeletonJoint::UpperArmLeft => t!("pose.studio.joint.upper_arm_left"),
        SkeletonJoint::ForearmLeft => t!("pose.studio.joint.forearm_left"),
        SkeletonJoint::HandLeft => t!("pose.studio.joint.hand_left"),
        SkeletonJoint::ShoulderRight => t!("pose.studio.joint.shoulder_right"),
        SkeletonJoint::UpperArmRight => t!("pose.studio.joint.upper_arm_right"),
        SkeletonJoint::ForearmRight => t!("pose.studio.joint.forearm_right"),
        SkeletonJoint::HandRight => t!("pose.studio.joint.hand_right"),
        SkeletonJoint::ThighLeft => t!("pose.studio.joint.thigh_left"),
        SkeletonJoint::ShinLeft => t!("pose.studio.joint.shin_left"),
        SkeletonJoint::FootLeft => t!("pose.studio.joint.foot_left"),
        SkeletonJoint::ToeLeft => t!("pose.studio.joint.toe_left"),
        SkeletonJoint::ThighRight => t!("pose.studio.joint.thigh_right"),
        SkeletonJoint::ShinRight => t!("pose.studio.joint.shin_right"),
        SkeletonJoint::FootRight => t!("pose.studio.joint.foot_right"),
        SkeletonJoint::ToeRight => t!("pose.studio.joint.toe_right"),
    }
    .into_owned()
}

fn character_name(choices: &[(String, String)], reference: &str) -> String {
    let normalized = normalize_character_reference(reference).trim_start_matches('@');
    choices
        .iter()
        .find(|(slug, _)| slug.eq_ignore_ascii_case(normalized))
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| reference.to_owned())
}

fn normalize_character_reference(reference: &str) -> &str {
    reference
        .trim()
        .trim_start_matches("@{")
        .trim_end_matches('}')
}

fn mirrored_partner_joint(joint: SkeletonJoint) -> SkeletonJoint {
    match joint {
        SkeletonJoint::HandLeft => SkeletonJoint::HandRight,
        SkeletonJoint::HandRight => SkeletonJoint::HandLeft,
        SkeletonJoint::ForearmLeft => SkeletonJoint::ForearmRight,
        SkeletonJoint::ForearmRight => SkeletonJoint::ForearmLeft,
        SkeletonJoint::ShoulderLeft => SkeletonJoint::ShoulderRight,
        SkeletonJoint::ShoulderRight => SkeletonJoint::ShoulderLeft,
        SkeletonJoint::UpperArmLeft => SkeletonJoint::UpperArmRight,
        SkeletonJoint::UpperArmRight => SkeletonJoint::UpperArmLeft,
        SkeletonJoint::FootLeft => SkeletonJoint::FootRight,
        SkeletonJoint::FootRight => SkeletonJoint::FootLeft,
        SkeletonJoint::ShinLeft => SkeletonJoint::ShinRight,
        SkeletonJoint::ShinRight => SkeletonJoint::ShinLeft,
        SkeletonJoint::ThighLeft => SkeletonJoint::ThighRight,
        SkeletonJoint::ThighRight => SkeletonJoint::ThighLeft,
        SkeletonJoint::ToeLeft => SkeletonJoint::ToeRight,
        SkeletonJoint::ToeRight => SkeletonJoint::ToeLeft,
        other => other,
    }
}

fn color_label(color_name: &str) -> String {
    match color_name {
        "blue" => t!("pose.studio.color.blue").into_owned(),
        "orange" => t!("pose.studio.color.orange").into_owned(),
        "green" => t!("pose.studio.color.green").into_owned(),
        "purple" => t!("pose.studio.color.purple").into_owned(),
        other => other.to_owned(),
    }
}

fn subject_color(rgb: [u8; 3]) -> Rgba {
    Rgba {
        r: rgb[0] as f32 / 255.0,
        g: rgb[1] as f32 / 255.0,
        b: rgb[2] as f32 / 255.0,
        a: 1.0,
    }
}

fn preview_frame_to_render_image(frame: &PreviewFrame) -> Option<Arc<RenderImage>> {
    let size = frame.size();
    let mut bgra = frame.rgba8().to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let buffer = RgbaImage::from_raw(size.width(), size.height(), bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use app::test_support::TestAppHarness;
    use app::{CreativeDefaults, NewSemanticProject, SymbolId, WorkspacePath as AppWorkspacePath};
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, TestAppContext, point, px};
    use theme::{ThemePreference, ThemeRegistry};

    use super::{PoseStudioPanel, PoseStudioState, SceneVec3, SkeletonJoint};

    #[test]
    fn character_labels_resolve_wrapped_ids_and_keep_unknown_references() {
        let choices = vec![("lin".to_owned(), "Lin".to_owned())];
        for reference in ["lin", "@Lin", "@{lin}"] {
            assert_eq!(super::character_name(&choices, reference), "Lin");
        }
        assert_eq!(super::character_name(&choices, "@{unknown}"), "@{unknown}");
    }

    const IMAGE_NODE: &str = r#"<image-gen id="shot01" name="Shot 01">
  <params provider="studio" model="image-preview" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#;

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn start_runtime() -> tokio::runtime::Runtime {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        runtime
    }

    fn pump(runtime: &tokio::runtime::Runtime) {
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
    }

    #[gpui_kit::test]
    fn panel_renders_a_preview_and_applies_a_joint_drag(cx: &mut TestAppContext) {
        let runtime = start_runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Pose Studio")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        runtime
            .block_on(handle.write_project_file(
                &AppWorkspacePath::parse("canvases/main/nodes/shot01.xml").expect("node path"),
                IMAGE_NODE,
                None,
            ))
            .expect("node written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        install_test_theme(cx);
        let target = app::NodeKey::new(
            app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
            SymbolId::parse("shot01").expect("node id"),
        );
        let (panel, window) =
            cx.add_window_view(|_window, cx| PoseStudioPanel::new(handle.clone(), target, cx));
        window.update(|_window, cx| {
            panel.update(cx, |panel, cx| panel.start(cx));
        });

        for _ in 0..300 {
            window.run_until_parked();
            let ready = window.update(|_window, cx| {
                let panel = panel.read(cx);
                panel.state.latest_render().is_some() && !panel.preview_in_flight
            });
            if ready {
                break;
            }
            pump(&runtime);
        }

        let (has_frame, joint_count, has_prompt, has_gizmo, hand_before) =
            window.update(|_window, cx| {
                let panel = panel.read(cx);
                (
                    panel.state.latest_render().is_some(),
                    panel.state.latest_projection().joints.len(),
                    panel.state.latest_prompt().is_some(),
                    panel.state.latest_gizmo().is_some(),
                    panel
                        .state
                        .scene()
                        .subjects
                        .first()
                        .map(|subject| subject.joint_position(SkeletonJoint::HandRight)),
                )
            });
        assert!(has_frame);
        assert_eq!(joint_count, 42);
        assert!(has_prompt);
        assert!(has_gizmo);

        let press = MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(12.0), px(12.0)),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.on_joint_down(
                    String::from("subject_1"),
                    SkeletonJoint::HandRight,
                    &press,
                    window,
                    cx,
                );
                panel.queue_joint_drag(18.0, -12.0, cx);
            });
        });

        for _ in 0..300 {
            window.run_until_parked();
            let settled = window.update(|_window, cx| {
                let panel = panel.read(cx);
                panel.drag_task.is_none() && !panel.preview_in_flight
            });
            if settled {
                break;
            }
            pump(&runtime);
        }

        let hand_after = window.update(|_window, cx| {
            panel
                .read(cx)
                .state
                .scene()
                .subjects
                .first()
                .map(|subject| subject.joint_position(SkeletonJoint::HandRight))
        });
        let hand_before = hand_before.expect("initial hand");
        let hand_after = hand_after.expect("dragged hand");
        assert!(hand_before.distance(hand_after) > 0.01);

        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn preview_frames_convert_rgba_to_bgra() {
        let size = app::PreviewSize::new(1, 1).expect("preview size");
        let frame = app::PreviewFrame::from_rgba8(size, vec![255, 0, 0, 255]).expect("frame");
        let image = super::preview_frame_to_render_image(&frame).expect("render image");
        assert_eq!(image.as_bytes(0), Some(&[0, 0, 255, 255][..]));
    }

    #[test]
    fn removing_and_adding_subjects_keeps_unique_ids_and_prunes_dangling_pins() {
        let mut state = PoseStudioState::default();
        state.apply_preset(app::PosePreset::DualHandHold);
        state.scene.subjects[1].pins.push(app::ContactPin::new(
            SkeletonJoint::HandLeft,
            app::ContactPinTarget::SubjectJoint {
                target_subject_id: String::from("subject_1"),
                target_joint: SkeletonJoint::HandRight,
                offset: SceneVec3::ZERO,
            },
            0.9,
        ));
        state.select_joint("subject_1", SkeletonJoint::HandRight);
        assert!(state.remove_selected_subject());
        assert!(state.add_subject());
        let ids = state
            .scene()
            .subjects
            .iter()
            .map(|subject| subject.subject_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        assert!(state.scene().validate().is_ok());
        assert!(state.scene().subjects.iter().all(|subject| {
            subject.pins.iter().all(|pin| {
                !matches!(
                    &pin.target,
                    app::ContactPinTarget::SubjectJoint {
                        target_subject_id,
                        ..
                    } if target_subject_id == "subject_1"
                )
            })
        }));
    }

    #[test]
    fn contact_pin_controls_and_document_reload_update_state() {
        let mut state = PoseStudioState::default();
        let baseline = state.active_pin_count();
        state.select_joint("subject_1", SkeletonJoint::Head);
        assert!(!state.selected_joint_pinned());
        assert!(state.pin_selected_joint_to_ground());
        assert!(state.selected_joint_pinned());
        assert_eq!(state.active_pin_count(), baseline + 1);

        state.select_joint("subject_1", SkeletonJoint::HandRight);
        assert!(state.pin_selected_joint_to_partner());
        assert!(state.is_joint_pinned("subject_1", SkeletonJoint::HandRight));
        assert_eq!(state.active_pin_count(), baseline + 2);
        let partner_pin = state.scene().subjects[0]
            .pins
            .iter()
            .find(|pin| pin.joint == SkeletonJoint::HandRight)
            .expect("partner pin");
        assert!(matches!(
            partner_pin.target,
            app::ContactPinTarget::SubjectJoint { offset, .. } if offset.length() > 0.04
        ));

        assert!(state.clear_selected_joint_pin());
        assert!(!state.is_joint_pinned("subject_1", SkeletonJoint::HandRight));
        assert_eq!(state.active_pin_count(), baseline + 1);

        let camera = app::OrbitCamera::default().orbit_by(30.0, 10.0);
        let document = app::PoseStudioDocument::new(state.scene().clone(), camera, true);
        let mut reloaded = PoseStudioState::default();
        reloaded.load_document(document);
        assert_eq!(reloaded.camera(), camera);
        assert!(reloaded.compose_two_slot_sheet());
        assert!(reloaded.is_joint_pinned("subject_1", SkeletonJoint::FootLeft));
    }
}
