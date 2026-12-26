use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::playback::PlaybackStatus;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, Size as ControlSize};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::AppDialogWindowExt as _;
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{
    DecodeTier, ThumbnailCache, ThumbnailPresentation, ThumbnailRequest,
};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::media::playback::{
    PlaybackOrigin, PlaybackSource, resolve_source_path, stop_current,
};
use crate::design::media::video::VideoPlayer;
use crate::design::{
    AppDialog, CheckboxField, DialogActions, DialogSize, EmptyState, EmptyStateVariant,
    InlineAlert, SelectTrigger, StatusTone, action_button, action_button_sized, check_menu_item,
    typography,
};
use crate::state::AppState;

const THUMBNAIL_BUDGET: usize = 33_554_432;
const MEDIA_HEIGHT_RATIO: f32 = 0.4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SeamReviewEvent {
    OpenAssembleFilm,
    LocateNode(app::NodeKey),
    OpenPromptHelp(app::NodeKey),
    RunVlmCheck { prompt: String },
    WriteReferencePrompt { prompt: String },
}

struct SeamCheck<'a> {
    outgoing: (&'a app::NodeKey, &'a str),
    incoming: (&'a app::NodeKey, &'a str),
    incoming_ready: bool,
    plan_read: bool,
    planned_ending: Option<&'a str>,
    planned_opening: Option<&'a str>,
}

fn vlm_check_prompt(check: &SeamCheck<'_>) -> String {
    let previous = check.outgoing.0.id().as_str();
    let next = check.incoming.0.id().as_str();
    let references = if check.incoming_ready {
        vec![
            format!("{previous}#last"),
            format!("{next}#first"),
            format!("{next}#at=50%"),
            format!("{next}#last"),
        ]
    } else {
        vec![format!("{previous}#at=50%"), format!("{previous}#last")]
    };
    let mut arguments = serde_json::json!({ "references": references });
    if let app::SymbolScope::Canvas(canvas) = check.incoming.0.scope() {
        arguments["canvas"] = serde_json::Value::from(canvas.as_str());
    }
    let planned = |state: Option<&str>| {
        state.map_or_else(
            || {
                if check.plan_read {
                    t!("seam_review.plan_unknown")
                } else {
                    t!("seam_review.plan_unread")
                }
                .into_owned()
            },
            str::to_owned,
        )
    };
    let ending = planned(check.planned_ending);
    let opening = planned(check.planned_opening);
    let rules = t!(
        "seam_review.vlm_rules",
        ending = ending,
        opening = opening,
        continues = route_label(app::SeamRepairRoute::ContinueFrame),
        reference = route_label(app::SeamRepairRoute::ReferenceTail),
        bridge = route_label(app::SeamRepairRoute::BridgeFrame),
        guide = route_label(app::SeamRepairRoute::GuideFrame)
    );
    let questions = if check.incoming_ready {
        t!(
            "seam_review.vlm_prompt",
            outgoing = check.outgoing.1,
            incoming = check.incoming.1,
            arguments = arguments
        )
    } else {
        t!(
            "seam_review.vlm_prompt_upcoming",
            outgoing = check.outgoing.1,
            incoming = check.incoming.1,
            arguments = arguments
        )
    };
    format!("{questions}\n\n{rules}")
}

fn route_key(route: app::SeamRepairRoute) -> &'static str {
    match route {
        app::SeamRepairRoute::ContinueFrame => "continue",
        app::SeamRepairRoute::ReferenceTail => "reference",
        app::SeamRepairRoute::BridgeFrame => "bridge",
        app::SeamRepairRoute::GuideFrame => "guide",
    }
}

fn route_label(route: app::SeamRepairRoute) -> String {
    match route {
        app::SeamRepairRoute::ContinueFrame => t!("seam_review.repair.continue"),
        app::SeamRepairRoute::ReferenceTail => t!("seam_review.repair.reference"),
        app::SeamRepairRoute::BridgeFrame => t!("seam_review.repair.bridge"),
        app::SeamRepairRoute::GuideFrame => t!("seam_review.repair.guide"),
    }
    .into_owned()
}

fn route_detail(route: app::SeamRepairRoute) -> String {
    match route {
        app::SeamRepairRoute::ContinueFrame => t!("seam_review.repair.continue_detail"),
        app::SeamRepairRoute::ReferenceTail => t!("seam_review.repair.reference_detail"),
        app::SeamRepairRoute::BridgeFrame => t!("seam_review.repair.bridge_detail"),
        app::SeamRepairRoute::GuideFrame => t!("seam_review.repair.guide_detail"),
    }
    .into_owned()
}

fn role_label(role: &str) -> String {
    crate::i18n::input_role_label(role)
        .unwrap_or_else(|| t!("canvas.semantic.role.attachment").into_owned())
}

fn input_list(inputs: &[app::SeamInput]) -> String {
    inputs
        .iter()
        .map(|input| {
            let role = role_label(input.role().as_str());
            if input.inline() {
                t!("seam_review.repair.input_inline", role = role, name = input.name())
            } else {
                t!("seam_review.repair.input", role = role, name = input.name())
            }
            .into_owned()
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn block_text(route: app::SeamRepairRoute, block: &app::SeamRepairBlock) -> String {
    let role = role_label(route.role().as_str());
    let frame = match route {
        app::SeamRepairRoute::ContinueFrame | app::SeamRepairRoute::BridgeFrame => true,
        app::SeamRepairRoute::ReferenceTail | app::SeamRepairRoute::GuideFrame => false,
    };
    match block {
        app::SeamRepairBlock::ClipMissing => t!("seam_review.repair.blocked.clip_missing"),
        app::SeamRepairBlock::Locked => t!("seam_review.repair.blocked.locked"),
        app::SeamRepairBlock::Loop => t!("seam_review.repair.blocked.loop"),
        app::SeamRepairBlock::AlreadyApplied => t!("seam_review.repair.blocked.applied"),
        app::SeamRepairBlock::StoryCut => t!("seam_review.repair.blocked.story_cut"),
        app::SeamRepairBlock::StateConflict => t!("seam_review.repair.blocked.state_conflict"),
        app::SeamRepairBlock::FramingDiffers { clip, shot } => t!(
            "seam_review.repair.blocked.framing",
            clip = crate::format::dimensions(clip.0, clip.1),
            shot = shot
        ),
        app::SeamRepairBlock::Unsupported if frame => {
            t!("seam_review.repair.blocked.no_frame_input", role = role)
        }
        app::SeamRepairBlock::Unsupported => {
            t!("seam_review.repair.blocked.no_reference_input", role = role)
        }
        app::SeamRepairBlock::Excluded(inputs) if frame => t!(
            "seam_review.repair.blocked.frame_excluded",
            role = role,
            inputs = input_list(inputs)
        ),
        app::SeamRepairBlock::Excluded(inputs) => t!(
            "seam_review.repair.blocked.reference_excluded",
            role = role,
            inputs = input_list(inputs)
        ),
        app::SeamRepairBlock::Full { maximum } => t!(
            "seam_review.repair.blocked.full",
            role = role,
            maximum = crate::format::integer(i64::try_from(*maximum).unwrap_or(i64::MAX))
        ),
    }
    .into_owned()
}

fn issue_text(issue: &app::ContinuityIssue) -> Option<String> {
    let text = match issue {
        app::ContinuityIssue::StateMismatch {
            outgoing,
            incoming,
            ending,
            opening,
            ..
        } => t!(
            "design.continuity.state_mismatch",
            outgoing = outgoing,
            incoming = incoming,
            ending = ending,
            opening = opening
        ),
        app::ContinuityIssue::VariantChanged {
            entity_name,
            outgoing,
            outgoing_variant,
            incoming,
            incoming_variant,
            ..
        } => t!(
            "design.continuity.variant_changed",
            entity = entity_name,
            outgoing = outgoing,
            outgoing_variant = outgoing_variant,
            incoming = incoming,
            incoming_variant = incoming_variant
        ),
        app::ContinuityIssue::AnchorMissing {
            entity_name,
            variant_name,
            ..
        } => t!(
            "design.continuity.anchor_missing",
            entity = entity_name,
            variant = variant_name
        ),
        _ => return None,
    };
    Some(text.into_owned())
}

fn still_prompt(plan: &app::SeamRepairPlan) -> String {
    match plan.planned_opening() {
        Some(opening) => t!("seam_review.repair.still_prompt_planned", opening = opening),
        None => t!("seam_review.repair.still_prompt"),
    }
    .into_owned()
}

fn reference_prompt(
    plan: &app::SeamRepairPlan,
    title: &str,
    still: Option<&app::NodeKey>,
) -> String {
    match still {
        Some(still) => t!(
            "seam_review.repair.guide_prompt",
            title = title,
            node = plan.incoming().id().as_str(),
            reference = format!("@{{{}}}", still.id())
        ),
        None => t!(
            "seam_review.repair.tail_prompt",
            title = title,
            node = plan.incoming().id().as_str(),
            reference = format!("@{{{}#last}}", plan.outgoing().id())
        ),
    }
    .into_owned()
}

pub(crate) fn frame_label(edge: app::SeamEdge, time: Duration) -> String {
    let seconds = format!("{:.2}", time.as_secs_f64());
    match edge {
        app::SeamEdge::First => t!("seam_review.frame.first", seconds = seconds),
        app::SeamEdge::Last => t!("seam_review.frame.last", seconds = seconds),
    }
    .into_owned()
}

enum PaneState {
    NoResult,
    Loading,
    Failed(SharedString),
    Ready {
        time: Duration,
        request: ThumbnailRequest,
        presentation: ThumbnailPresentation,
    },
}

struct SeamPane {
    edge: app::SeamEdge,
    shot: app::SeamShot,
    state: PaneState,
}

impl SeamPane {
    fn new(edge: app::SeamEdge, shot: &app::SeamShot) -> Self {
        Self {
            edge,
            shot: shot.clone(),
            state: if shot.clip().is_some() {
                PaneState::Loading
            } else {
                PaneState::NoResult
            },
        }
    }

    fn key(&self) -> &'static str {
        match self.edge {
            app::SeamEdge::First => "incoming",
            app::SeamEdge::Last => "outgoing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaybackStage {
    Opening,
    Playing,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaybackStep {
    Wait,
    Start,
    NextClip,
    Finish,
}

fn playback_step(
    edge: app::SeamEdge,
    stage: PlaybackStage,
    status: PlaybackStatus,
    position: Duration,
) -> PlaybackStep {
    match (stage, status, edge) {
        (PlaybackStage::Opening, PlaybackStatus::Ready, _) => PlaybackStep::Start,
        (PlaybackStage::Playing, PlaybackStatus::Ended, app::SeamEdge::Last) => {
            PlaybackStep::NextClip
        }
        (PlaybackStage::Playing, PlaybackStatus::Ended, app::SeamEdge::First) => {
            PlaybackStep::Finish
        }
        (PlaybackStage::Playing, PlaybackStatus::Playing, app::SeamEdge::First)
            if position >= app::SEAM_PREVIEW =>
        {
            PlaybackStep::Finish
        }
        _ => PlaybackStep::Wait,
    }
}

#[derive(Clone)]
struct SeamClips {
    outgoing: PathBuf,
    incoming: PathBuf,
    start: Duration,
}

struct SeamPlayback {
    edge: app::SeamEdge,
    stage: PlaybackStage,
    clips: SeamClips,
    player: Entity<VideoPlayer>,
    _observation: Subscription,
}

enum RepairState {
    Idle,
    Loading,
    Failed(SharedString),
    Ready(Box<app::SeamRepairPlan>),
}

struct RepairChoice {
    route: app::SeamRepairRoute,
    confirmed: bool,
}

#[derive(Clone, Copy)]
enum RepairStep {
    Apply,
    Undo,
}

struct AppliedRepair {
    plan: app::SeamRepairPlan,
    route: app::SeamRepairRoute,
    receipt: app::SeamRepairReceipt,
    undoable: bool,
}

pub(crate) struct SeamReview {
    app_state: Entity<AppState>,
    node: app::NodeKey,
    loading: bool,
    error: Option<SharedString>,
    seams: Vec<app::VideoSeam>,
    selected: usize,
    panes: Vec<SeamPane>,
    thumbnails: Entity<ThumbnailCache>,
    playback: Option<SeamPlayback>,
    playback_error: bool,
    load_task: Option<Task<()>>,
    frame_job: Option<(app::CancellationToken, Task<()>)>,
    playback_task: Option<Task<()>>,
    repair: RepairState,
    repair_task: Option<Task<()>>,
    choice: Option<RepairChoice>,
    applying: Option<Task<()>>,
    applied: Option<AppliedRepair>,
    repair_error: Option<(RepairStep, SharedString)>,
    snapshot: Option<Arc<app::SemanticSnapshot>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<SeamReviewEvent> for SeamReview {}

impl SeamReview {
    pub(crate) fn new(
        app_state: Entity<AppState>,
        node: app::NodeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, THUMBNAIL_BUDGET, cx));
        let subscriptions = [
            cx.observe(&thumbnails, |review, _, cx| review.sync_presentations(cx)),
            cx.observe_in(&app_state, window, |review, _, window, cx| {
                review.follow_project(window, cx);
            }),
            cx.on_release(|review, _| review.cancel_frames()),
        ];
        let snapshot = app_state.read(cx).semantic_snapshot().cloned();
        let mut review = Self {
            app_state,
            node,
            loading: false,
            error: None,
            seams: Vec::new(),
            selected: 0,
            panes: Vec::new(),
            thumbnails,
            playback: None,
            playback_error: false,
            load_task: None,
            frame_job: None,
            playback_task: None,
            repair: RepairState::Idle,
            repair_task: None,
            choice: None,
            applying: None,
            applied: None,
            repair_error: None,
            snapshot,
            _subscriptions: subscriptions,
        };
        review.load(window, cx);
        review
    }

    fn cancel_frames(&mut self) {
        if let Some((cancel, _)) = self.frame_job.take() {
            cancel.cancel();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.load_task = None;
        self.repair_task = None;
        self.cancel_frames();
        self.stop_playback(cx);
    }

    fn stop_playback(&mut self, cx: &mut Context<Self>) {
        self.playback_task = None;
        self.playback_error = false;
        if let Some(playback) = self.playback.take() {
            playback.player.update(cx, |player, cx| player.close(cx));
        }
        cx.notify();
    }

    fn follow_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_applied(cx);
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        if snapshot.as_ref().map(Arc::as_ptr) == self.snapshot.as_ref().map(Arc::as_ptr) {
            return;
        }
        self.snapshot = snapshot;
        if self.applying.is_none() {
            self.refresh(window, cx);
        }
    }

    fn sync_applied(&mut self, cx: &mut Context<Self>) {
        let Some(applied) = &mut self.applied else {
            return;
        };
        let undoable = match self
            .app_state
            .read(cx)
            .handle()
            .seam_repair_status(&applied.receipt)
        {
            app::SeamRepairStatus::Undoable => true,
            app::SeamRepairStatus::Applied => false,
            app::SeamRepairStatus::Replaced => {
                self.applied = None;
                cx.notify();
                return;
            }
        };
        if applied.undoable != undoable {
            applied.undoable = undoable;
            cx.notify();
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.plan().filter(|_| !self.loading) else {
            self.load(window, cx);
            return;
        };
        let outgoing = plan.outgoing().clone();
        let incoming = plan.incoming().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        self.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let seams = handle.video_seams(node).await;
            let plan = handle
                .seam_repair_plan(outgoing, incoming, app::CancellationToken::new())
                .await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                let is_current = seams.is_ok_and(|seams| seams == review.seams)
                    && plan.is_ok_and(|plan| review.plan() == Some(&plan));
                if !is_current && review.applying.is_none() {
                    review.load(window, cx);
                }
            }) {
                logging::debug!(reason = ?error, "seam refresh dropped");
            }
        }));
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        self.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = handle.video_seams(node).await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                review.loading = false;
                match result {
                    Ok(seams) => {
                        let current = review.seams.get(review.selected);
                        let index = seams
                            .iter()
                            .position(|seam| {
                                current.is_some_and(|current| {
                                    current.outgoing().node() == seam.outgoing().node()
                                        && current.incoming().node() == seam.incoming().node()
                                })
                            })
                            .or_else(|| {
                                let incoming = current?.incoming().node();
                                seams
                                    .iter()
                                    .position(|seam| seam.incoming().node() == incoming)
                            })
                            .unwrap_or_default();
                        review.seams = seams;
                        review.select(index, window, cx);
                    }
                    Err(error) => {
                        review.error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam list update dropped");
            }
        }));
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_frames();
        self.stop_playback(cx);
        self.selected = index;
        self.panes = self
            .seams
            .get(index)
            .map(|seam| {
                vec![
                    SeamPane::new(app::SeamEdge::Last, seam.outgoing()),
                    SeamPane::new(app::SeamEdge::First, seam.incoming()),
                ]
            })
            .unwrap_or_default();
        let clips = self
            .panes
            .iter()
            .filter_map(|pane| Some((pane.edge, pane.shot.clip()?.clone())))
            .collect::<Vec<_>>();
        let cancel = app::CancellationToken::new();
        self.load_repair(cancel.clone(), window, cx);
        let handle = self.app_state.read(cx).handle().clone();
        let job_cancel = cancel.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            for (edge, clip) in clips {
                let result = handle
                    .video_edge_frame(clip, edge, job_cancel.clone())
                    .await;
                if let Err(error) = this.update_in(cx, |review, window, cx| {
                    review.apply_frame(edge, result, window, cx);
                }) {
                    logging::debug!(reason = ?error, "seam frame update dropped");
                    return;
                }
            }
        });
        self.frame_job = Some((cancel, task));
    }

    fn load_repair(
        &mut self,
        cancel: app::CancellationToken,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choice = None;
        self.repair_task = None;
        let Some(seam) = self.seams.get(self.selected) else {
            self.repair = RepairState::Idle;
            return;
        };
        self.repair = RepairState::Loading;
        let handle = self.app_state.read(cx).handle().clone();
        let outgoing = seam.outgoing().node().clone();
        let incoming = seam.incoming().node().clone();
        self.repair_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = handle.seam_repair_plan(outgoing, incoming, cancel).await;
            if let Err(error) = this.update_in(cx, |review, _, cx| {
                review.repair = match result {
                    Ok(plan) => RepairState::Ready(Box::new(plan)),
                    Err(error) => {
                        RepairState::Failed(crate::i18n::localize_error(&error).message.into())
                    }
                };
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam repair options dropped");
            }
        }));
    }

    fn plan(&self) -> Option<&app::SeamRepairPlan> {
        match &self.repair {
            RepairState::Ready(plan) => Some(plan),
            RepairState::Idle | RepairState::Loading | RepairState::Failed(_) => None,
        }
    }

    fn choose(&mut self, route: app::SeamRepairRoute, cx: &mut Context<Self>) {
        self.applied = None;
        self.repair_error = None;
        self.choice = Some(RepairChoice {
            route,
            confirmed: route != app::SeamRepairRoute::ContinueFrame,
        });
        cx.notify();
    }

    fn apply_repair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.applying.is_some() {
            return;
        }
        let Some(choice) = self.choice.as_ref().filter(|choice| choice.confirmed) else {
            return;
        };
        let route = choice.route;
        let (Some(plan), Some(seam)) = (self.plan().cloned(), self.seams.get(self.selected))
        else {
            return;
        };
        let request = app::SeamRepairRequest::new(plan.clone(), route).with_still(
            t!(
                "canvas.semantic.keyframe.first_name",
                name = seam.incoming().title()
            ),
            still_prompt(&plan),
        );
        let handle = self.app_state.read(cx).handle().clone();
        self.repair_error = None;
        self.applying = Some(cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .apply_seam_repair(request, app::CancellationToken::new())
                .await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                review.applying = None;
                match result {
                    Ok(receipt) => {
                        review.applied = Some(AppliedRepair {
                            plan,
                            route,
                            receipt,
                            undoable: false,
                        });
                        review.sync_applied(cx);
                        review.load(window, cx);
                    }
                    Err(error) => {
                        review.repair_failed(RepairStep::Apply, &error, window, cx);
                    }
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam repair result dropped");
            }
        }));
        cx.notify();
    }

    fn repair_failed(
        &mut self,
        step: RepairStep,
        error: &app::AppError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_applied(cx);
        self.load(window, cx);
        self.repair_error = Some((step, crate::i18n::localize_error(error).message.into()));
    }

    fn undo_repair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.applying.is_some() {
            return;
        }
        let Some(applied) = &self.applied else {
            return;
        };
        let epoch = applied.plan.epoch().clone();
        let transaction = applied.receipt.transaction().transaction().clone();
        let handle = self.app_state.read(cx).handle().clone();
        self.repair_error = None;
        self.applying = Some(cx.spawn_in(window, async move |this, cx| {
            let result = handle.undo_project_transaction(epoch, transaction).await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                review.applying = None;
                match result {
                    Ok(_) => {
                        review.applied = None;
                        review.load(window, cx);
                    }
                    Err(error) => {
                        review.repair_failed(RepairStep::Undo, &error, window, cx);
                    }
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam repair undo dropped");
            }
        }));
        cx.notify();
    }

    fn apply_frame(
        &mut self,
        edge: app::SeamEdge,
        result: Result<app::SeamFrame, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.iter_mut().find(|pane| pane.edge == edge) else {
            return;
        };
        pane.state = match result {
            Ok(frame) => {
                let viewport = window.viewport_size();
                let request = ThumbnailRequest::new(
                    MediaItem::new(
                        SharedString::from(format!("seam-frame-{}", pane.key())),
                        pane.shot.title().to_owned(),
                        app::AssetType::Image,
                        MediaSource::Encoded(frame.image().clone()),
                    ),
                    Size {
                        width: viewport.width / 2.,
                        height: viewport.height * MEDIA_HEIGHT_RATIO,
                    },
                    window.scale_factor(),
                    MediaFit::Contain,
                    DecodeTier::Viewer,
                );
                PaneState::Ready {
                    time: frame.time(),
                    presentation: self.thumbnails.read(cx).presentation(&request),
                    request,
                }
            }
            Err(error) => {
                PaneState::Failed(crate::i18n::localize_error(&error).message.into())
            }
        };
        let requests = self
            .panes
            .iter()
            .filter_map(|pane| match &pane.state {
                PaneState::Ready { request, .. } => Some(request.clone()),
                PaneState::NoResult | PaneState::Loading | PaneState::Failed(_) => None,
            })
            .collect();
        self.thumbnails.update(cx, |cache, cx| {
            cache.replace_interest(requests, Vec::new(), window, cx);
        });
        cx.notify();
    }

    fn sync_presentations(&mut self, cx: &mut Context<Self>) {
        let cache = self.thumbnails.read(cx);
        for pane in &mut self.panes {
            if let PaneState::Ready {
                request,
                presentation,
                ..
            } = &mut pane.state
            {
                *presentation = cache.presentation(request);
            }
        }
        cx.notify();
    }

    fn preview_inputs(&self) -> Option<(app::WorkspacePath, app::WorkspacePath, Duration)> {
        let [outgoing, incoming] = self.panes.as_slice() else {
            return None;
        };
        let PaneState::Ready { time, .. } = &outgoing.state else {
            return None;
        };
        Some((
            outgoing.shot.clip()?.clone(),
            incoming.shot.clip()?.clone(),
            time.saturating_sub(app::SEAM_PREVIEW),
        ))
    }

    fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((outgoing, incoming, start)) = self.preview_inputs() else {
            return;
        };
        self.stop_playback(cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.playback_task = Some(cx.spawn_in(window, async move |this, cx| {
            let outgoing =
                resolve_source_path(Some(&handle), &MediaSource::ProjectFile(outgoing)).await;
            let incoming =
                resolve_source_path(Some(&handle), &MediaSource::ProjectFile(incoming)).await;
            if let Err(error) = this.update_in(cx, |review, window, cx| {
                match outgoing.zip(incoming) {
                    Some((outgoing, incoming)) => review.start_clip(
                        app::SeamEdge::Last,
                        SeamClips {
                            outgoing,
                            incoming,
                            start,
                        },
                        window,
                        cx,
                    ),
                    None => review.playback_error = true,
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "seam playback update dropped");
            }
        }));
    }

    fn start_clip(
        &mut self,
        edge: app::SeamEdge,
        clips: SeamClips,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.iter().find(|pane| pane.edge == edge) else {
            return;
        };
        let path = match edge {
            app::SeamEdge::Last => clips.outgoing.clone(),
            app::SeamEdge::First => clips.incoming.clone(),
        };
        let source = PlaybackSource::new(path)
            .label(pane.shot.title().to_owned())
            .origin(PlaybackOrigin::Viewer);
        let id = SharedString::from(format!("seam-player-{}", pane.key()));
        self.playback = None;
        let player = cx.new(|cx| {
            VideoPlayer::new(id, source, window, cx)
                .autoplay_muted(false)
                .loop_(false)
        });
        let observation = cx.observe_in(&player, window, |review, player, window, cx| {
            review.advance_playback(&player, window, cx);
        });
        self.playback = Some(SeamPlayback {
            edge,
            stage: PlaybackStage::Opening,
            clips,
            player,
            _observation: observation,
        });
        cx.notify();
    }

    fn advance_playback(
        &mut self,
        player: &Entity<VideoPlayer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(playback) = self
            .playback
            .as_mut()
            .filter(|playback| playback.player == *player)
        else {
            return;
        };
        let (status, position) = {
            let snapshot = player.read(cx).snapshot();
            (snapshot.status, snapshot.position)
        };
        match playback_step(playback.edge, playback.stage, status, position) {
            PlaybackStep::Wait => {}
            PlaybackStep::Start => {
                playback.stage = PlaybackStage::Playing;
                let start =
                    (playback.edge == app::SeamEdge::Last).then_some(playback.clips.start);
                player.update(cx, |player, cx| {
                    if let Some(start) = start {
                        player.seek(start, cx);
                    }
                    player.toggle_transport(cx);
                });
            }
            PlaybackStep::NextClip => {
                let clips = playback.clips.clone();
                self.start_clip(app::SeamEdge::First, clips, window, cx);
            }
            PlaybackStep::Finish => {
                playback.stage = PlaybackStage::Finished;
                if status == PlaybackStatus::Playing {
                    player.update(cx, |player, cx| player.toggle_transport(cx));
                }
                cx.notify();
            }
        }
    }

    fn seam_label(seam: &app::VideoSeam) -> String {
        t!(
            "seam_review.pair",
            outgoing = seam.outgoing().title(),
            incoming = seam.incoming().title()
        )
        .into_owned()
    }

    fn render_header(&self, seam: &app::VideoSeam, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let (join, detail) = match seam.join() {
            app::SeamJoin::Continue => (
                t!("seam_review.join.continue"),
                t!("seam_review.join.continue_detail"),
            ),
            _ => (t!("seam_review.join.cut"), t!("seam_review.join.cut_detail")),
        };
        let picker = (self.seams.len() > 1).then(|| {
            let review = cx.weak_entity();
            let labels = self.seams.iter().map(Self::seam_label).collect::<Vec<_>>();
            let selected = self.selected;
            SelectTrigger::new("seam-review-picker")
                .label(Self::seam_label(seam))
                .accessibility_label(t!("seam_review.picker"))
                .max_w_full()
                .dropdown_menu(move |menu, _, cx| {
                    labels
                        .iter()
                        .cloned()
                        .enumerate()
                        .fold(menu, |menu, (index, label)| {
                            let review = review.clone();
                            menu.item(
                                check_menu_item(label, index == selected, None, cx).on_click(
                                    move |_, window, cx| {
                                        if let Some(review) = review.upgrade() {
                                            review.update(cx, |review, cx| {
                                                review.applied = None;
                                                review.repair_error = None;
                                                review.select(index, window, cx);
                                            });
                                        }
                                    },
                                ),
                            )
                        })
                })
        });
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .children(picker)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(ControlSize::XSmall)
                            .child(SharedString::from(join.into_owned())),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(detail.into_owned())),
                    ),
            )
            .into_any_element()
    }

    fn render_frame(pane: &SeamPane) -> AnyElement {
        let id = SharedString::from(format!("seam-review-frame-{}", pane.key()));
        let frame = match &pane.state {
            PaneState::Ready {
                request,
                presentation,
                ..
            } => MediaFrame::new(id, request.item.source().clone())
                .presentation(presentation.clone()),
            PaneState::NoResult | PaneState::Loading | PaneState::Failed(_) => {
                let state = match pane.state {
                    PaneState::Failed(_) => MediaState::Broken,
                    PaneState::Loading => MediaState::Loading,
                    PaneState::NoResult | PaneState::Ready { .. } => MediaState::PosterUnavailable,
                };
                MediaFrame::new(id, MediaSource::Placeholder(state))
                    .asset_type(app::AssetType::Video)
                    .show_state_copy(false)
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(frame.fit(MediaFit::Contain).fill_container())
            .into_any_element()
    }

    fn render_caption(&self, pane: &SeamPane, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let (side, locate) = match pane.edge {
            app::SeamEdge::Last => (
                t!("seam_review.outgoing"),
                t!("seam_review.locate_outgoing"),
            ),
            app::SeamEdge::First => (
                t!("seam_review.incoming"),
                t!("seam_review.locate_incoming"),
            ),
        };
        let detail: SharedString = match &pane.state {
            PaneState::NoResult => t!("seam_review.no_result").into_owned().into(),
            PaneState::Loading => t!("seam_review.reading_frame").into_owned().into(),
            PaneState::Failed(message) => message.clone(),
            PaneState::Ready { time, .. } => SharedString::from(frame_label(pane.edge, *time)),
        };
        let failed = matches!(pane.state, PaneState::Failed(_));
        let selected = self.selected;
        let node = pane.shot.node().clone();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(side.into_owned())),
            )
            .child(
                typography(
                    div().truncate(),
                    TypographyRole::Body,
                    theme.style.default_size,
                    cx,
                )
                .child(SharedString::from(pane.shot.title().to_owned())),
            )
            .child(
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(if failed {
                        theme.colors.status.danger
                    } else {
                        theme.colors.text.secondary
                    })
                    .child(detail),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .child(
                        action_button_sized(
                            SharedString::from(format!("seam-review-locate-{}", pane.key())),
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .icon(Icon::new(concept(Concept::Focus)))
                        .label(locate)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SeamReviewEvent::LocateNode(node.clone()));
                        })),
                    )
                    .when(failed, |actions| {
                        actions.child(
                            action_button_sized(
                                SharedString::from(format!("seam-review-retry-{}", pane.key())),
                                true,
                                ControlSize::Small,
                                cx,
                            )
                            .ghost()
                            .label(t!("seam_review.retry"))
                            .on_click(cx.listener(move |review, _, window, cx| {
                                review.select(selected, window, cx);
                            })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_actions(&self, seam: &app::VideoSeam, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let can_play = self.preview_inputs().is_some();
        let missing = self.panes.iter().any(|pane| pane.shot.clip().is_none());
        let mut play = action_button("seam-review-play", can_play, cx)
            .icon(Icon::new(concept(Concept::Run)))
            .label(if self.playback.is_some() {
                t!("seam_review.play_again")
            } else {
                t!("seam_review.play")
            })
            .on_click(cx.listener(|review, _, window, cx| review.play(window, cx)));
        if !can_play {
            play = play.tooltip(if missing {
                t!("seam_review.play_needs_results")
            } else {
                t!("seam_review.play_needs_frame")
            });
        }
        let can_check = seam.outgoing().clip().is_some();
        let mut check = action_button("seam-review-vlm-check", can_check, cx)
            .ghost()
            .label(t!("seam_review.vlm_check"))
            .on_click(cx.listener(|review, _, _, cx| {
                if let Some(seam) = review.seams.get(review.selected) {
                    let (outgoing, incoming) = (seam.outgoing(), seam.incoming());
                    let plan = review.plan();
                    cx.emit(SeamReviewEvent::RunVlmCheck {
                        prompt: vlm_check_prompt(&SeamCheck {
                            outgoing: (outgoing.node(), outgoing.title()),
                            incoming: (incoming.node(), incoming.title()),
                            incoming_ready: incoming.clip().is_some(),
                            plan_read: plan.is_some(),
                            planned_ending: plan.and_then(|plan| plan.planned_ending()),
                            planned_opening: plan.and_then(|plan| plan.planned_opening()),
                        }),
                    });
                }
            }));
        if !can_check {
            check = check.tooltip(t!("seam_review.vlm_check_needs_results"));
        }
        let incoming = seam.incoming().node().clone();
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap(theme.style.space.control_gap)
            .child(play)
            .when(self.playback.is_some(), |actions| {
                actions.child(
                    action_button("seam-review-frames", true, cx)
                        .ghost()
                        .label(t!("seam_review.show_frames"))
                        .on_click(cx.listener(|review, _, _, cx| review.stop_playback(cx))),
                )
            })
            .child(check)
            .child(
                action_button("seam-review-assemble-film", true, cx)
                    .ghost()
                    .label(t!("seam_review.open_assemble_film"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(SeamReviewEvent::OpenAssembleFilm);
                    })),
            )
            .child(
                action_button("seam-review-prompt-help", true, cx)
                    .ghost()
                    .label(t!("seam_review.open_prompt_help"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SeamReviewEvent::OpenPromptHelp(incoming.clone()));
                    })),
            )
            .into_any_element()
    }

    fn render_applied(&self, applied: &AppliedRepair, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let still = applied.receipt.still().cloned();
        let detail = match applied.route {
            app::SeamRepairRoute::ContinueFrame => t!("seam_review.repair.applied.continue"),
            app::SeamRepairRoute::ReferenceTail => t!("seam_review.repair.applied.reference"),
            app::SeamRepairRoute::BridgeFrame => t!("seam_review.repair.applied.bridge"),
            app::SeamRepairRoute::GuideFrame => t!("seam_review.repair.applied.guide"),
        };
        let mut alert = InlineAlert::new(
            "seam-review-repair-applied",
            t!("seam_review.repair.applied.title"),
        )
        .tone(StatusTone::Success)
        .detail(detail);
        if applied.undoable {
            alert = alert.action(
                action_button_sized(
                    "seam-review-repair-undo",
                    self.applying.is_none(),
                    ControlSize::Small,
                    cx,
                )
                .label(t!("seam_review.repair.undo"))
                .on_click(cx.listener(|review, _, window, cx| review.undo_repair(window, cx))),
            );
        }
        let writes_prompt = match applied.route {
            app::SeamRepairRoute::ReferenceTail | app::SeamRepairRoute::GuideFrame => true,
            app::SeamRepairRoute::ContinueFrame | app::SeamRepairRoute::BridgeFrame => false,
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(alert)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .children(still.map(|still| {
                        action_button_sized(
                            "seam-review-locate-still",
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .icon(Icon::new(concept(Concept::Focus)))
                        .label(t!("seam_review.repair.locate_still"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SeamReviewEvent::LocateNode(still.clone()));
                        }))
                    }))
                    .when(writes_prompt, |actions| {
                        actions.child(
                            action_button_sized(
                                "seam-review-reference-prompt",
                                true,
                                ControlSize::Small,
                                cx,
                            )
                            .label(t!("seam_review.repair.write_prompt"))
                            .on_click(cx.listener(|review, _, _, cx| {
                                let Some(applied) = &review.applied else {
                                    return;
                                };
                                let title = review
                                    .seams
                                    .iter()
                                    .map(app::VideoSeam::incoming)
                                    .find(|shot| shot.node() == applied.plan.incoming())
                                    .map_or_else(
                                        || applied.plan.incoming().id().as_str(),
                                        app::SeamShot::title,
                                    );
                                cx.emit(SeamReviewEvent::WriteReferencePrompt {
                                    prompt: reference_prompt(
                                        &applied.plan,
                                        title,
                                        applied.receipt.still(),
                                    ),
                                });
                            })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_option(
        &self,
        option: &app::SeamRepairOption,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let route = option.route();
        let blocked = option.blocked().map(|block| block_text(route, block));
        let chosen = self
            .choice
            .as_ref()
            .is_some_and(|choice| choice.route == route);
        let enabled = blocked.is_none() && self.applying.is_none();
        let mut choose = action_button_sized(
            SharedString::from(format!("seam-review-repair-{}", route_key(route))),
            enabled,
            ControlSize::Small,
            cx,
        )
        .label(t!("seam_review.repair.choose"))
        .accessibility_label(route_label(route))
        .on_click(cx.listener(move |review, _, _, cx| review.choose(route, cx)));
        if let Some(reason) = &blocked {
            choose = choose.tooltip(reason.clone());
        }
        let caption = |text: String, color: Hsla, cx: &App| {
            typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                .text_color(color)
                .child(SharedString::from(text))
        };
        let heading = h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .gap(theme.style.space.section_gap)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                            .child(SharedString::from(route_label(route))),
                    )
                    .child(caption(
                        route_detail(route),
                        theme.colors.text.secondary,
                        cx,
                    ))
                    .children(blocked.map(|reason| {
                        caption(
                            t!("seam_review.repair.unavailable", reason = reason).into_owned(),
                            theme.colors.text.muted,
                            cx,
                        )
                    })),
            )
            .when(!chosen, |row| row.child(choose));
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(heading)
            .when(chosen, |row| row.child(self.render_confirmation(option, cx)))
            .into_any_element()
    }

    fn render_confirmation(
        &self,
        option: &app::SeamRepairOption,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let route = option.route();
        let role = role_label(route.role().as_str());
        let adds = if route.creates_still() {
            t!("seam_review.repair.adds_still", role = role)
        } else {
            t!("seam_review.repair.adds_tail", role = role)
        };
        let mut lines = vec![adds.into_owned()];
        if !option.replaces().is_empty() {
            lines.push(
                t!(
                    "seam_review.repair.replaces",
                    inputs = input_list(option.replaces())
                )
                .into_owned(),
            );
        }
        if let Some(plan) = self.plan().filter(|_| route.creates_still()) {
            if plan.looks().is_empty() {
                lines.push(t!("seam_review.repair.no_looks").into_owned());
            }
            if !plan.missing_looks().is_empty() {
                lines.push(
                    t!(
                        "seam_review.repair.missing_looks",
                        names = plan.missing_looks().join(" · ")
                    )
                    .into_owned(),
                );
            }
        }
        lines.push(t!("seam_review.repair.nothing_generated").into_owned());
        let confirmed = self.choice.as_ref().is_some_and(|choice| choice.confirmed);
        let applying = self.applying.is_some();
        let mut apply = action_button_sized(
            "seam-review-repair-apply",
            confirmed && !applying,
            ControlSize::Small,
            cx,
        )
        .primary()
        .label(if applying {
            t!("seam_review.repair.applying")
        } else {
            t!("seam_review.repair.apply")
        })
        .on_click(cx.listener(|review, _, window, cx| review.apply_repair(window, cx)));
        if !confirmed {
            apply = apply.tooltip(t!("seam_review.repair.confirm_first"));
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .children(lines.into_iter().map(|line| {
                typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(line))
            }))
            .when(route == app::SeamRepairRoute::ContinueFrame, |body| {
                body.child(
                    CheckboxField::new("seam-review-repair-confirm", confirmed)
                        .label(t!("seam_review.repair.continue_confirm"))
                        .with_size(ControlSize::Small)
                        .on_change(cx.listener(|review, checked: &bool, _, cx| {
                            if let Some(choice) = &mut review.choice {
                                choice.confirmed = *checked;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .child(apply)
                    .child(
                        action_button_sized(
                            "seam-review-repair-cancel",
                            !applying,
                            ControlSize::Small,
                            cx,
                        )
                        .ghost()
                        .label(t!("seam_review.repair.cancel"))
                        .on_click(cx.listener(|review, _, _, cx| {
                            review.choice = None;
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_repair(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let body = v_flex()
            .id("seam-review-repair")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(
                        typography(
                            div(),
                            TypographyRole::PanelTitle,
                            theme.style.default_size,
                            cx,
                        )
                        .child(SharedString::from(t!("seam_review.repair.title").into_owned())),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(SharedString::from(
                                t!("seam_review.repair.detail").into_owned(),
                            )),
                    ),
            )
            .children(
                self.applied
                    .as_ref()
                    .map(|applied| self.render_applied(applied, cx)),
            )
            .children(self.repair_error.clone().map(|(step, error)| {
                let title = match step {
                    RepairStep::Apply => t!("seam_review.repair.failed"),
                    RepairStep::Undo => t!("seam_review.repair.undo_failed"),
                };
                InlineAlert::new("seam-review-repair-error", title)
                .tone(StatusTone::Danger)
                .detail(error)
            }));
        match &self.repair {
            RepairState::Idle | RepairState::Loading => body
                .child(
                    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from(
                            t!("seam_review.repair.loading").into_owned(),
                        )),
                )
                .into_any_element(),
            RepairState::Failed(error) => body
                .child(
                    InlineAlert::new(
                        "seam-review-repair-unavailable",
                        t!("seam_review.repair.load_failed"),
                    )
                    .tone(StatusTone::Danger)
                    .detail(error.clone())
                    .action(
                        action_button_sized(
                            "seam-review-repair-retry",
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .label(t!("seam_review.retry"))
                        .on_click(cx.listener(|review, _, window, cx| {
                            review.select(review.selected, window, cx);
                        })),
                    ),
                )
                .into_any_element(),
            RepairState::Ready(plan) => {
                let issues = plan.issues().iter().filter_map(issue_text).collect::<Vec<_>>();
                body.when(!issues.is_empty(), |body| {
                    body.child(
                        InlineAlert::new(
                            "seam-review-continuity",
                            t!("seam_review.repair.issues"),
                        )
                        .tone(StatusTone::Warning)
                        .detail(issues.join("\n")),
                    )
                })
                .children(
                    plan.options()
                        .iter()
                        .map(|option| self.render_option(option, cx)),
                )
                .into_any_element()
            }
        }
    }
}

impl Render for SeamReview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let body = v_flex()
            .id("seam-review-body")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap);
        if let Some(error) = &self.error {
            return body.child(
                InlineAlert::new("seam-review-error", t!("seam_review.load_failed"))
                    .tone(StatusTone::Danger)
                    .detail(error.clone())
                    .action(
                        action_button_sized(
                            "seam-review-reload",
                            true,
                            ControlSize::Small,
                            cx,
                        )
                        .label(t!("seam_review.retry"))
                        .on_click(cx.listener(|review, _, window, cx| review.load(window, cx))),
                    ),
            );
        }
        if self.loading {
            return body.child(
                typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(t!("seam_review.loading").into_owned())),
            );
        }
        let Some(seam) = self.seams.get(self.selected) else {
            return body.child(
                EmptyState::new(
                    "seam-review-empty",
                    Icon::new(concept(Concept::Compare)),
                    t!("seam_review.empty_title"),
                )
                .variant(EmptyStateVariant::Compact)
                .description(t!("seam_review.empty_detail")),
            );
        };
        let height = window.viewport_size().height * MEDIA_HEIGHT_RATIO;
        let media = match &self.playback {
            Some(playback) => div()
                .w_full()
                .h(height)
                .child(playback.player.clone())
                .into_any_element(),
            None => h_flex()
                .w_full()
                .h(height)
                .gap(theme.style.space.section_gap)
                .children(self.panes.iter().map(Self::render_frame))
                .into_any_element(),
        };
        let header = self.render_header(seam, cx);
        let captions = self
            .panes
            .iter()
            .map(|pane| self.render_caption(pane, cx))
            .collect::<Vec<_>>();
        let actions = self.render_actions(seam, cx);
        let repair = self.render_repair(cx);
        body.child(header)
            .child(media)
            .when(self.playback_error, |body| {
                body.child(
                    InlineAlert::new(
                        "seam-review-playback-error",
                        t!("seam_review.playback_failed"),
                    )
                    .tone(StatusTone::Danger),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(theme.style.space.section_gap)
                    .children(captions),
            )
            .child(actions)
            .child(repair)
    }
}

pub(crate) fn open_seam_review_dialog(
    review: Entity<SeamReview>,
    window: &mut Window,
    cx: &mut App,
) {
    stop_current(cx);
    window.open_app_dialog(cx, move |window, cx| {
        let margin = cx.global::<AppTheme>().style.layout.overlay_edge_margin;
        let closing = review.clone();
        AppDialog::new("seam-review")
            .size(DialogSize::Preview)
            .title(t!("seam_review.title"))
            .actions(DialogActions::new().cancel(t!("shell.action.close")))
            .max_h(window.viewport_size().height - margin * 2.)
            .child(review.clone())
            .on_close(move |_, cx| closing.update(cx, |review, cx| review.close(cx)))
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use app::SeamEdge;
    use app::playback::PlaybackStatus;
    use app::test_support::TestAppHarness;
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

    use super::{
        PlaybackStage, PlaybackStep, SeamCheck, SeamReview, block_text, playback_step,
        vlm_check_prompt,
    };
    use crate::i18n::{LocalePreference, scope_locale};
    use crate::state::AppState;

    async fn write(handle: &app::AppHandle, path: &str, text: &str) {
        let path = app::WorkspacePath::parse(path).expect("path");
        let revision = handle
            .project_file_revision(&path)
            .await
            .expect("file revision");
        handle
            .write_project_file(&path, text, revision)
            .await
            .expect("write project file");
    }

    fn settle(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        review: &Entity<SeamReview>,
        reached: impl Fn(&SeamReview) -> bool,
    ) -> bool {
        for _ in 0..600 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(50));
            window.run_until_parked();
            if window.update(|_, cx| reached(review.read(cx))) {
                return true;
            }
        }
        false
    }

    #[gpui_kit::test]
    fn repairs_follow_the_project_and_keep_the_users_choice(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        let video = |id: &str, prompt: &str| {
            format!(
                "<video-gen id=\"{id}\" name=\"{id}\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>{prompt}</prompt>\n</video-gen>\n"
            )
        };
        let edit = |path: &str, text: &str| {
            runtime.block_on(async {
                write(&handle, path, text).await;
                handle
                    .refresh_semantic_snapshot()
                    .await
                    .expect("snapshot refreshed");
            });
        };
        runtime.block_on(async {
            handle
                .create_semantic_project(app::NewSemanticProject::new(
                    directory.path().to_path_buf(),
                    "Seams",
                ))
                .await
                .expect("project created");
            let outputs = directory.path().join("media/outputs");
            std::fs::create_dir_all(&outputs).expect("media directory");
            std::fs::write(outputs.join("opening.mp4"), "clip").expect("write clip");
            write(
                &handle,
                "canvases/main/nodes/opening.xml",
                &video("opening", "Rain."),
            )
            .await;
            write(
                &handle,
                "canvases/main/results/opening.json",
                r#"{"version":2,"node":"opening","src":"media/outputs/opening.mp4"}"#,
            )
            .await;
            write(
                &handle,
                "canvases/main/canvas.json",
                r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Seams","layout":{"opening":{"position":{"x":0,"y":0}},"next":{"position":{"x":480,"y":0}}},"nodes":[]}"#,
            )
            .await;
        });
        edit("canvases/main/nodes/next.xml", &video("next", "Rain."));
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let node = app::NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
            app::SymbolId::parse("next").expect("node"),
        );
        let (review, window) =
            cx.add_window_view(|window, cx| SeamReview::new(state, node, window, cx));
        let continue_block = |review: &SeamReview| {
            review
                .plan()
                .filter(|_| !review.loading)
                .and_then(|plan| plan.option(app::SeamRepairRoute::ContinueFrame))
                .map(|option| option.blocked().cloned())
        };
        assert!(settle(&runtime, window, &review, |review| {
            continue_block(review) == Some(None)
        }));

        window.update(|_, cx| {
            review.update(cx, |review, cx| {
                review.choose(app::SeamRepairRoute::BridgeFrame, cx);
            });
        });
        edit(
            "entities/lin.xml",
            "<entity id=\"lin\" kind=\"character\" name=\"Lin\">\n  <variant id=\"default\" name=\"Coat\">\n    <desc>Grey coat</desc>\n  </variant>\n</entity>\n",
        );
        assert!(settle(&runtime, window, &review, |review| {
            review
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.row("lin").is_some())
        }));
        for _ in 0..20 {
            assert!(settle(&runtime, window, &review, |review| review.choice.is_some()));
        }

        edit("canvases/main/nodes/next.xml", &video("next", "Heavy rain."));
        assert!(settle(&runtime, window, &review, |review| {
            review.choice.is_none() && continue_block(review) == Some(None)
        }));

        window.update(|window, cx| {
            review.update(cx, |review, cx| {
                review.choose(app::SeamRepairRoute::ContinueFrame, cx);
                if let Some(choice) = &mut review.choice {
                    choice.confirmed = true;
                }
                review.apply_repair(window, cx);
            });
        });
        for _ in 0..20 {
            assert!(settle(&runtime, window, &review, |review| {
                review.applied.as_ref().is_some_and(|applied| applied.undoable)
                    && continue_block(review)
                        == Some(Some(app::SeamRepairBlock::AlreadyApplied))
            }));
        }

        runtime
            .block_on(handle.undo_project())
            .expect("undo")
            .expect("undo step");
        assert!(settle(&runtime, window, &review, |review| {
            review.applied.is_none() && continue_block(review) == Some(None)
        }));
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    fn node(id: &str) -> app::NodeKey {
        app::NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("ep01").expect("canvas")),
            app::SymbolId::parse(id).expect("node"),
        )
    }

    #[test]
    fn vlm_check_names_the_seam_frames_and_stays_read_only() {
        for (locale, read_only, unavailable) in [
            (LocalePreference::En, "do not edit files", "cannot be viewed"),
            (LocalePreference::ZhCn, "不要修改文件", "无法查看"),
        ] {
            let _locale = scope_locale(locale, None);
            for (incoming_ready, references) in [
                (
                    true,
                    r##"["shot01#last","shot02#first","shot02#at=50%","shot02#last"]"##,
                ),
                (false, r##"["shot01#at=50%","shot01#last"]"##),
            ] {
                let prompt = vlm_check_prompt(&SeamCheck {
                    outgoing: (&node("shot01"), "Rain"),
                    incoming: (&node("shot02"), "Door"),
                    incoming_ready,
                    plan_read: true,
                    planned_ending: Some("Lin holds the cup"),
                    planned_opening: None,
                });
                for expected in [
                    references,
                    r#""canvas":"ep01""#,
                    "Rain",
                    "Door",
                    "visual-review",
                    "crop",
                    "Uncertain",
                    "continuity_state_at",
                    "Lin holds the cup",
                    read_only,
                    unavailable,
                ] {
                    assert!(prompt.contains(expected), "{expected} missing in {prompt}");
                }
                assert!(!prompt.contains("%{"));
            }
        }
    }

    #[test]
    fn every_blocked_repair_explains_itself_in_both_languages() {
        for locale in [LocalePreference::En, LocalePreference::ZhCn] {
            let _locale = scope_locale(locale, None);
            for route in app::SeamRepairRoute::ALL {
                for block in [
                    app::SeamRepairBlock::ClipMissing,
                    app::SeamRepairBlock::Locked,
                    app::SeamRepairBlock::Loop,
                    app::SeamRepairBlock::AlreadyApplied,
                    app::SeamRepairBlock::StoryCut,
                    app::SeamRepairBlock::StateConflict,
                    app::SeamRepairBlock::FramingDiffers {
                        clip: (720, 1280),
                        shot: "16:9".to_owned(),
                    },
                    app::SeamRepairBlock::Unsupported,
                    app::SeamRepairBlock::Excluded(Vec::new()),
                    app::SeamRepairBlock::Full { maximum: 9 },
                ] {
                    let text = block_text(route, &block);
                    assert!(!text.contains("%{"), "{text}");
                    assert!(!text.starts_with("seam_review."), "{text}");
                }
            }
        }
    }

    #[test]
    fn preview_plays_the_outgoing_tail_then_one_second_of_the_incoming_clip() {
        let step = |edge, stage, status, milliseconds| {
            playback_step(edge, stage, status, Duration::from_millis(milliseconds))
        };
        for edge in [SeamEdge::Last, SeamEdge::First] {
            assert_eq!(
                step(edge, PlaybackStage::Opening, PlaybackStatus::Loading, 0),
                PlaybackStep::Wait
            );
            assert_eq!(
                step(edge, PlaybackStage::Opening, PlaybackStatus::Ready, 0),
                PlaybackStep::Start
            );
            assert_eq!(
                step(edge, PlaybackStage::Playing, PlaybackStatus::Error, 0),
                PlaybackStep::Wait
            );
        }
        for (edge, status, milliseconds, expected) in [
            (SeamEdge::Last, PlaybackStatus::Playing, 4_500, PlaybackStep::Wait),
            (SeamEdge::Last, PlaybackStatus::Ended, 5_000, PlaybackStep::NextClip),
            (SeamEdge::First, PlaybackStatus::Playing, 900, PlaybackStep::Wait),
            (SeamEdge::First, PlaybackStatus::Playing, 1_000, PlaybackStep::Finish),
            (SeamEdge::First, PlaybackStatus::Ended, 600, PlaybackStep::Finish),
        ] {
            assert_eq!(
                step(edge, PlaybackStage::Playing, status, milliseconds),
                expected
            );
        }
        assert_eq!(
            step(
                SeamEdge::First,
                PlaybackStage::Finished,
                PlaybackStatus::Playing,
                2_000
            ),
            PlaybackStep::Wait
        );
    }
}
