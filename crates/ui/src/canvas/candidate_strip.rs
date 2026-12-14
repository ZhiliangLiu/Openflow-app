use gpui_kit::base::{Selectable as _, h_flex, v_flex};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Sizable as _, Size as ComponentSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::toast::Toast;
use crate::design::{
    HorizontalScroller, StatusBadge, StatusTone, Surface, SurfaceVariant, action_button,
    check_menu_item, diagnostic_message, typography,
};
use crate::state::{AppState, AppStateEvent};

const DAY_MILLISECONDS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CandidateStripPhase {
    #[default]
    Idle,
    Running,
    AwaitingVerification,
    AwaitingChoice,
    Failed {
        retryable: bool,
    },
}

impl CandidateStripPhase {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Idle => "node.candidate.state.idle",
            Self::Running => "node.candidate.state.running",
            Self::AwaitingVerification => "node.candidate.state.verifying",
            Self::AwaitingChoice => "node.candidate.state.choosing",
            Self::Failed { retryable: true } => "node.candidate.state.failed_retryable",
            Self::Failed { retryable: false } => "node.candidate.state.failed",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Idle => StatusTone::Neutral,
            Self::Running => StatusTone::Running,
            Self::AwaitingVerification | Self::AwaitingChoice => StatusTone::Warning,
            Self::Failed { .. } => StatusTone::Danger,
        }
    }
}

pub fn remaining_days(expires_at_milliseconds: i64, now_milliseconds: i64) -> i64 {
    let remaining = expires_at_milliseconds.saturating_sub(now_milliseconds);
    if remaining <= 0 {
        return 0;
    }
    remaining
        .saturating_add(DAY_MILLISECONDS - 1)
        .saturating_div(DAY_MILLISECONDS)
}

pub fn now_milliseconds() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn preview_label(preview: &app::CandidateTakePreview) -> SharedString {
    match preview {
        app::CandidateTakePreview::Media {
            media_type,
            mime_type,
            size_bytes,
            width,
            height,
            duration_milliseconds,
        } => {
            let kind = match media_type {
                app::MediaType::Image => t!("node.candidate.media.image"),
                app::MediaType::Video => t!("node.candidate.media.video"),
                app::MediaType::Audio => t!("node.candidate.media.audio"),
                _ => t!("node.candidate.media.other"),
            };
            let dimensions = width.zip(*height).map(|(width, height)| {
                t!(
                    "node.candidate.dimensions",
                    size = crate::format::dimensions(width, height)
                )
                .into_owned()
            });
            let length_label = duration_milliseconds.map(|milliseconds| {
                let seconds = milliseconds / 1000;
                let nanoseconds = ((milliseconds % 1000) * 1_000_000) as u32;
                t!(
                    "node.candidate.duration",
                    length = crate::format::media_duration(std::time::Duration::new(
                        seconds,
                        nanoseconds
                    ))
                )
                .into_owned()
            });
            let details = [
                Some(mime_type.to_uppercase()),
                dimensions,
                length_label,
                Some(crate::format::size(*size_bytes)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            SharedString::from(
                t!(
                    "node.candidate.preview",
                    kind = kind.into_owned(),
                    details = details
                )
                .into_owned(),
            )
        }
        app::CandidateTakePreview::Text { excerpt, .. } => SharedString::from(excerpt.clone()),
        _ => t!("node.candidate.media.other").into_owned().into(),
    }
}

fn candidate_error_text(error: &app::AppError) -> SharedString {
    let code = error.code().as_str();
    if code.starts_with("project_model.") {
        SharedString::from(diagnostic_message(code))
    } else {
        SharedString::from(crate::i18n::localize_error(error).message)
    }
}

pub fn candidate_cost(take: &app::CandidateTake) -> Option<SharedString> {
    take.cost()
        .map(|cost| SharedString::from(cost.price().to_owned()))
}

pub fn candidate_time(take: &app::CandidateTake, now: i64) -> SharedString {
    SharedString::from(crate::format::date_time(
        take.created_at_milliseconds(),
        now.max(0) as u64,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendedEntityTarget {
    pub entity: app::SymbolId,
    pub variant: app::SymbolId,
    pub display_label: String,
    pub placement: app::EntityMediaPlacement,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PendingCandidateAction {
    SaveToEntity(RecommendedEntityTarget),
    AdoptAndSave(RecommendedEntityTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CandidateConfirmationReason {
    StaleTake,
    PrimarySelfRead,
}

#[derive(Clone, Debug)]
struct PendingCandidateConfirmation {
    action: PendingCandidateAction,
    take: app::CandidateTake,
    stale_confirmed: bool,
    primary_change_confirmed: bool,
    reason: CandidateConfirmationReason,
}

pub struct CandidateStrip {
    app_state: Entity<AppState>,
    node: app::SymbolId,
    candidates: Vec<app::CandidateTake>,
    selected: usize,
    phase: CandidateStripPhase,
    loading: bool,
    adopting: bool,
    stale_choice: Option<app::CandidateTakeId>,
    pending_confirmation: Option<PendingCandidateConfirmation>,
    source_entity_hint: Option<(app::SymbolId, app::SymbolId)>,
    last_adopted: Option<app::CandidateTakeId>,
    focus_handle: FocusHandle,
    error: Option<SharedString>,
    _subscription: Subscription,
    _observed: Subscription,
}

impl CandidateStrip {
    pub fn new(app_state: Entity<AppState>, node: app::SymbolId, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(event, AppStateEvent::TasksUpdated) {
                this.sync_from_state(cx);
            }
        });
        let observed = cx.observe(&app_state, |this, _, cx| {
            this.sync_from_state(cx);
        });
        let focus_handle = cx.focus_handle().tab_stop(true);
        let mut strip = Self {
            app_state,
            node,
            candidates: Vec::new(),
            selected: 0,
            phase: CandidateStripPhase::Idle,
            loading: false,
            adopting: false,
            stale_choice: None,
            pending_confirmation: None,
            source_entity_hint: None,
            last_adopted: None,
            focus_handle,
            error: None,
            _subscription: subscription,
            _observed: observed,
        };
        strip.refresh(cx);
        strip
    }

    pub fn node(&self) -> &app::SymbolId {
        &self.node
    }

    pub fn phase(&self) -> CandidateStripPhase {
        self.phase
    }

    pub fn candidates(&self) -> &[app::CandidateTake] {
        &self.candidates
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_candidate(&self) -> Option<&app::CandidateTake> {
        self.candidates.get(self.selected)
    }

    pub fn stale_choice(&self) -> Option<&app::CandidateTakeId> {
        self.stale_choice.as_ref()
    }

    pub fn last_adopted(&self) -> Option<&app::CandidateTakeId> {
        self.last_adopted.as_ref()
    }

    pub fn last_error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn set_phase(&mut self, phase: CandidateStripPhase, cx: &mut Context<Self>) {
        if self.phase != phase {
            self.phase = phase;
            cx.notify();
        }
    }

    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.candidates.is_empty() {
            return;
        }
        let index = index.min(self.candidates.len() - 1);
        if self.selected != index {
            self.selected = index;
            self.stale_choice = None;
            self.pending_confirmation = None;
            cx.notify();
        }
    }

    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_add(1), cx);
    }

    pub fn select_previous(&mut self, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }

    pub fn ingest(&mut self, candidates: Vec<app::CandidateTake>, cx: &mut Context<Self>) {
        self.candidates = candidates;
        if self.selected >= self.candidates.len() {
            self.selected = self.candidates.len().saturating_sub(1);
        }
        if self
            .stale_choice
            .as_ref()
            .is_some_and(|id| !self.candidates.iter().any(|take| take.id() == id))
        {
            self.stale_choice = None;
            self.pending_confirmation = None;
        }
        if !self.candidates.is_empty() && self.phase == CandidateStripPhase::Idle {
            self.phase = CandidateStripPhase::AwaitingChoice;
        }
        cx.notify();
    }

    fn sync_from_state(&mut self, cx: &mut Context<Self>) {
        let candidates = self
            .app_state
            .read(cx)
            .semantic_candidates(&self.node)
            .map(<[app::CandidateTake]>::to_vec);
        if let Some(candidates) = candidates {
            self.ingest(candidates, cx);
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let node = self.node.clone();
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = crate::state::runtime::run_task(handle.semantic_candidate_takes(node));
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(error) = this.update(cx, |strip, cx| {
                strip.loading = false;
                match result {
                    Ok(candidates) => strip.ingest(candidates, cx),
                    Err(error) => {
                        strip.error = Some(candidate_error_text(&error));
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate strip update failed");
            }
        })
        .detach();
    }

    pub fn adopt_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(take) = self.selected_candidate().cloned() else {
            return;
        };
        self.adopt_take_confirmed(take, false, window, cx);
    }

    pub fn adopt_take(
        &mut self,
        take: app::CandidateTake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adopt_take_confirmed(take, false, window, cx);
    }

    fn adopt_take_confirmed(
        &mut self,
        take: app::CandidateTake,
        confirm_stale: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adopting {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let request_epoch = epoch.clone();
        let request = app::AdoptSemanticTake::new(
            epoch,
            self.node.clone(),
            take.id().clone(),
            snapshot.version(),
        );
        let request = if confirm_stale {
            request.with_stale_confirmation()
        } else {
            request
        };
        self.adopting = true;
        self.error = None;
        cx.notify();
        let strip = cx.entity();
        let outcome = take.id().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .adopt_semantic_take(request.clone(), Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |strip_state, window, cx| {
                strip_state.adopting = false;
                match result {
                    Ok(receipt) => {
                        strip_state.stale_choice = None;
                        strip_state.last_adopted = Some(outcome.clone());
                        strip_state.push_adopted_toast(
                            &strip,
                            request_epoch.clone(),
                            receipt,
                            window,
                            cx,
                        );
                        strip_state.refresh(cx);
                    }
                    Err(error) if error.code().as_str() == "project_model.stale_plan" => {
                        strip_state.stale_choice = Some(outcome.clone());
                    }
                    Err(error) => {
                        strip_state.error = Some(candidate_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate adoption update failed");
            }
        })
        .detach();
    }

    fn push_adopted_toast(
        &self,
        strip: &Entity<Self>,
        epoch: app::ProjectEpoch,
        receipt: app::TransactionReceipt,
        window: &mut Window,
        cx: &mut App,
    ) {
        let toast_id = SharedString::from(format!("candidate-adopted-{}", self.node.as_str()));
        if !receipt.recorded_in_history() {
            Toast::success(t!("node.candidate.adopted_not_undoable").into_owned())
                .id1::<Self>(toast_id)
                .push(window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let strip = strip.clone();
        let transaction = receipt.transaction().clone();
        Toast::success(t!("node.candidate.adopted").into_owned())
            .id1::<Self>(toast_id)
            .action(
                t!("node.candidate.undo").into_owned(),
                move |_window, cx| {
                    let handle = handle.clone();
                    let strip = strip.clone();
                    let epoch = epoch.clone();
                    let transaction = transaction.clone();
                    strip.update(cx, |strip_state, cx| {
                        strip_state.adopting = true;
                        cx.notify();
                    });
                    cx.spawn(async move |cx| {
                        let result = handle.undo_project_transaction(epoch, transaction).await;
                        strip.update(cx, |strip_state, cx| {
                            strip_state.adopting = false;
                            match result {
                                Ok(_) => strip_state.refresh(cx),
                                Err(error) => {
                                    strip_state.error = Some(candidate_error_text(&error));
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                },
            )
            .push(window, cx);
    }

    pub fn set_source_entity_hint(
        &mut self,
        hint: Option<(app::SymbolId, app::SymbolId)>,
        cx: &mut Context<Self>,
    ) {
        self.source_entity_hint = hint;
        cx.notify();
    }

    pub fn recommended_entity_target(&self, cx: &App) -> Option<RecommendedEntityTarget> {
        let snapshot = self
            .app_state
            .read(cx)
            .handle()
            .semantic_snapshot()
            .ok()?;
        resolve_recommended_entity_target(snapshot.core(), &self.node, self.source_entity_hint.as_ref())
    }

    fn execute_candidate_action(
        &mut self,
        action: PendingCandidateAction,
        take: app::CandidateTake,
        stale_confirmed: bool,
        primary_change_confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adopting {
            return;
        }
        match action {
            PendingCandidateAction::SaveToEntity(target_spec) => {
                self.run_entity_save_action(
                    false,
                    target_spec,
                    take,
                    stale_confirmed,
                    primary_change_confirmed,
                    window,
                    cx,
                );
            }
            PendingCandidateAction::AdoptAndSave(target_spec) => {
                self.run_entity_save_action(
                    true,
                    target_spec,
                    take,
                    stale_confirmed,
                    primary_change_confirmed,
                    window,
                    cx,
                );
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "explicit confirmation flags avoid hidden state")]
    fn run_entity_save_action(
        &mut self,
        adopt_and_save: bool,
        target_spec: RecommendedEntityTarget,
        take: app::CandidateTake,
        stale_confirmed: bool,
        primary_change_confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let Ok(snapshot) = handle.semantic_snapshot() else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let Some(entity_row) = snapshot.row(target_spec.entity.as_str()) else {
            self.error = Some(t!("node.candidate.project_unavailable").into_owned().into());
            cx.notify();
            return;
        };
        let entity_file = entity_row.file().to_owned();
        let snapshot_version = snapshot.version();
        let request_epoch = epoch.clone();
        let node = self.node.clone();
        let outcome = take.id().clone();
        let pending_action = if adopt_and_save {
            PendingCandidateAction::AdoptAndSave(target_spec.clone())
        } else {
            PendingCandidateAction::SaveToEntity(target_spec.clone())
        };
        self.adopting = true;
        self.error = None;
        cx.notify();
        let strip = cx.entity();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let entity_path = app::WorkspacePath::parse(&entity_file)?;
                let entity_bytes = handle.read_project_file(&entity_path).await?;
                let entity_revision = app::FileRevision::from_bytes(&entity_bytes);
                let mut target = app::EntityMediaTarget::new(
                    target_spec.entity.clone(),
                    target_spec.variant.clone(),
                    entity_revision,
                    target_spec.placement,
                );
                if primary_change_confirmed {
                    target = target.with_primary_change_confirmed();
                }
                if adopt_and_save {
                    let mut adopt = app::AdoptSemanticTake::new(
                        epoch,
                        node,
                        take.id().clone(),
                        snapshot_version,
                    );
                    if stale_confirmed {
                        adopt = adopt.with_stale_confirmation();
                    }
                    handle
                        .adopt_semantic_take_and_save(adopt, target, Default::default())
                        .await
                        .map(|receipt| receipt.transaction().clone())
                } else {
                    let source = app::EntityImageSource::candidate(node, take.id().clone());
                    let save = app::SaveEntityImageRequest::new(epoch, source, target);
                    handle
                        .save_entity_image(save, Default::default())
                        .await
                        .map(|receipt| receipt.transaction().clone())
                }
            }
            .await;
            if let Err(error) = this.update_in(cx, |strip_state, window, cx| {
                strip_state.adopting = false;
                match result {
                    Ok(receipt) => {
                        strip_state.stale_choice = None;
                        strip_state.pending_confirmation = None;
                        if adopt_and_save {
                            strip_state.last_adopted = Some(outcome.clone());
                            strip_state.push_adopted_toast(
                                &strip,
                                request_epoch.clone(),
                                receipt,
                                window,
                                cx,
                            );
                        } else {
                            Toast::success(t!("node.candidate.saved_to_entity").into_owned())
                                .push(window, cx);
                        }
                        strip_state.refresh(cx);
                    }
                    Err(error) if error.code().as_str() == "project_model.stale_plan" => {
                        strip_state.stale_choice = Some(outcome.clone());
                        strip_state.pending_confirmation = Some(PendingCandidateConfirmation {
                            action: pending_action,
                            take,
                            stale_confirmed,
                            primary_change_confirmed,
                            reason: CandidateConfirmationReason::StaleTake,
                        });
                    }
                    Err(error)
                        if error.code().as_str()
                            == "app.entity_primary_self_read_confirmation_required" =>
                    {
                        strip_state.pending_confirmation = Some(PendingCandidateConfirmation {
                            action: pending_action,
                            take,
                            stale_confirmed,
                            primary_change_confirmed,
                            reason: CandidateConfirmationReason::PrimarySelfRead,
                        });
                    }
                    Err(error) => {
                        strip_state.error = Some(candidate_error_text(&error));
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "candidate entity save update failed");
            }
        })
        .detach();
    }

    pub fn confirm_stale_adoption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending_confirmation.clone() {
            match pending.reason {
                CandidateConfirmationReason::StaleTake => {
                    self.execute_candidate_action(
                        pending.action,
                        pending.take,
                        true,
                        pending.primary_change_confirmed,
                        window,
                        cx,
                    );
                }
                CandidateConfirmationReason::PrimarySelfRead => {
                    self.execute_candidate_action(
                        pending.action,
                        pending.take,
                        pending.stale_confirmed,
                        true,
                        window,
                        cx,
                    );
                }
            }
            return;
        }
        let Some(take) = self.stale_choice.clone().and_then(|id| {
            self.candidates
                .iter()
                .find(|take| take.id() == &id)
                .cloned()
        }) else {
            return;
        };
        self.adopt_take_confirmed(take, true, window, cx);
    }

    fn adopt_clicked(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(take) = self.candidates.get(index).cloned() {
            self.selected = index;
            self.pending_confirmation = None;
            self.adopt_take_confirmed(take, false, window, cx);
        }
    }

    fn adopt_and_save_clicked(
        &mut self,
        index: usize,
        target: RecommendedEntityTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(take) = self.candidates.get(index).cloned() {
            self.selected = index;
            self.pending_confirmation = None;
            self.execute_candidate_action(
                PendingCandidateAction::AdoptAndSave(target),
                take,
                false,
                false,
                window,
                cx,
            );
        }
    }

    fn save_only_clicked(
        &mut self,
        index: usize,
        target: RecommendedEntityTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(take) = self.candidates.get(index).cloned() {
            self.selected = index;
            self.pending_confirmation = None;
            self.execute_candidate_action(
                PendingCandidateAction::SaveToEntity(target),
                take,
                false,
                false,
                window,
                cx,
            );
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" | "left" => self.select_previous(cx),
            "down" | "right" => self.select_next(cx),
            "enter" => self.adopt_selected(window, cx),
            _ => {}
        }
    }
}

impl Render for CandidateStrip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let now = now_milliseconds();
        let selected = self.selected;
        let rows = self
            .candidates
            .iter()
            .enumerate()
            .map(|(index, take)| {
                let cost = candidate_cost(take);
                let days = take
                    .trash_expires_at_milliseconds()
                    .map(|expires| remaining_days(expires, now));
                let preview = preview_label(take.preview());
                let time = candidate_time(take, now);
                let selected = index == selected;
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .interactive(SharedString::from(format!(
                        "candidate-{}-{}",
                        self.node.as_str(),
                        take.id()
                    )))
                    .selected(selected)
                    .w_full()
                    .min_w_0()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme.style.space.control_gap)
                                    .child(
                                        typography(
                                            div().flex_1().min_w_0().truncate(),
                                            TypographyRole::Body,
                                            ComponentSize::Small,
                                            cx,
                                        )
                                        .child(preview),
                                    )
                                    .child(
                                        typography(
                                            div(),
                                            TypographyRole::Caption,
                                            ComponentSize::Small,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.muted)
                                        .child(time),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme.style.space.control_gap)
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .gap(theme.style.space.control_gap)
                                            .when_some(cost, |row, cost| {
                                                row.child(
                                                    typography(
                                                        div(),
                                                        TypographyRole::Caption,
                                                        ComponentSize::Small,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.secondary)
                                                    .child(cost),
                                                )
                                            })
                                            .when_some(days, |row, days| {
                                                row.child(
                                                    typography(
                                                        div(),
                                                        TypographyRole::Caption,
                                                        ComponentSize::Small,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.muted)
                                                    .child(t!(
                                                        "node.candidate.trash_days",
                                                        days = crate::format::integer(days)
                                                    )),
                                                )
                                            }),
                                    )
                                    .child({
                                        let recommended = self.recommended_entity_target(cx);
                                        let saves_to_entity = self
                                            .app_state
                                            .read(cx)
                                            .handle()
                                            .semantic_snapshot()
                                            .ok()
                                            .and_then(|snapshot| {
                                                snapshot
                                                    .row(self.node.as_str())
                                                    .and_then(|row| row.generation_kind())
                                            })
                                            == Some(app::GenerationKind::Image);
                                        let targets_state = self.app_state.clone();
                                        let strip_weak = cx.weak_entity();
                                        h_flex()
                                            .items_center()
                                            .gap(theme.style.space.control_gap)
                                            .when_some(recommended.clone(), |row, target| {
                                                let label = t!(
                                                    "node.candidate.adopt_and_save",
                                                    target = target.display_label
                                                );
                                                row.child(
                                                    action_button(
                                                        SharedString::from(format!(
                                                            "candidate-adopt-save-{}-{}",
                                                            self.node.as_str(),
                                                            take.id()
                                                        )),
                                                        !self.adopting,
                                                        cx,
                                                    )
                                                    .xsmall()
                                                    .label(label)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.adopt_and_save_clicked(
                                                                index,
                                                                target.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                            .child(
                                                action_button(
                                                    SharedString::from(format!(
                                                        "candidate-adopt-{}-{}",
                                                        self.node.as_str(),
                                                        take.id()
                                                    )),
                                                    !self.adopting,
                                                    cx,
                                                )
                                                .xsmall()
                                                .when(recommended.is_some(), |btn| btn.outline())
                                                .label(if recommended.is_some() {
                                                    t!("node.candidate.adopt_only")
                                                } else {
                                                    t!("node.candidate.adopt")
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.adopt_clicked(index, window, cx);
                                                    },
                                                )),
                                            )
                                            .when(saves_to_entity, |row| {
                                                let take_id = take.id().to_string();
                                                let node_str = self.node.as_str().to_owned();
                                                row.child(
                                                    action_button(
                                                        SharedString::from(format!(
                                                            "candidate-save-entity-{node_str}-{take_id}"
                                                        )),
                                                        !self.adopting,
                                                        cx,
                                                    )
                                                    .xsmall()
                                                    .outline()
                                                    .dropdown_caret(true)
                                                    .label(t!("node.candidate.save_to_entity"))
                                                    .dropdown_menu(move |menu, _, cx| {
                                                        entity_save_targets(&targets_state, cx).iter().fold(
                                                            menu,
                                                            |menu, target| {
                                                                let save_strip = strip_weak.clone();
                                                                let save_target = target.clone();
                                                                let primary_strip = strip_weak.clone();
                                                                let mut primary_target = target.clone();
                                                                primary_target.placement =
                                                                    app::EntityMediaPlacement::SetPrimary;
                                                                let append_label = format!(
                                                                    "{} ({})",
                                                                    target.display_label,
                                                                    t!("node.candidate.placement.append")
                                                                );
                                                                let primary_label = format!(
                                                                    "{} ({})",
                                                                    target.display_label,
                                                                    t!("node.candidate.placement.set_primary")
                                                                );
                                                                menu.item(
                                                                    check_menu_item(
                                                                        append_label,
                                                                        false,
                                                                        None,
                                                                        cx,
                                                                    )
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            if let Some(strip) =
                                                                                save_strip.upgrade()
                                                                            {
                                                                                strip.update(
                                                                                    cx,
                                                                                    |this, cx| {
                                                                                        this.save_only_clicked(
                                                                                            index,
                                                                                            save_target.clone(),
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                );
                                                                            }
                                                                        },
                                                                    ),
                                                                )
                                                                .item(
                                                                    check_menu_item(
                                                                        primary_label,
                                                                        false,
                                                                        None,
                                                                        cx,
                                                                    )
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            if let Some(strip) =
                                                                                primary_strip.upgrade()
                                                                            {
                                                                                strip.update(
                                                                                    cx,
                                                                                    |this, cx| {
                                                                                        this.save_only_clicked(
                                                                                            index,
                                                                                            primary_target.clone(),
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                );
                                                                            }
                                                                        },
                                                                    ),
                                                                )
                                                            },
                                                        )
                                                    }),
                                                )
                                            })
                                    }),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(index, cx);
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let confirmation_reason = self
            .pending_confirmation
            .as_ref()
            .map(|pending| pending.reason)
            .or_else(|| {
                self.stale_choice
                    .is_some()
                    .then_some(CandidateConfirmationReason::StaleTake)
            });
        v_flex()
            .id(ElementId::Name(
                format!("candidate-strip-{}", self.node.as_str()).into(),
            ))
            .test_support()
            .track_focus(&self.focus_handle)
            .key_context("CandidateStrip")
            .on_key_down(cx.listener(Self::key_down))
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::SectionTitle, size, cx)
                            .child(t!("node.candidate.title")),
                    )
                    .child(StatusBadge::new(
                        self.phase.tone(),
                        t!(self.phase.label_key()),
                    )),
            )
            .when(self.loading, |strip| {
                strip.child(
                    typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("node.candidate.loading")),
                )
            })
            .when(
                self.candidates.is_empty()
                    && !self.loading
                    && self.phase != CandidateStripPhase::Idle,
                |strip| {
                    strip.child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!(self.phase.label_key())),
                    )
                },
            )
            .when(!self.candidates.is_empty(), |strip| {
                strip.child(
                    HorizontalScroller::new(ElementId::Name(
                        format!("candidate-strip-row-{}", self.node.as_str()).into(),
                    ))
                    .children(rows),
                )
            })
            .when_some(confirmation_reason, |strip, reason| {
                let (message, confirm_label) = match reason {
                    CandidateConfirmationReason::StaleTake => (
                        t!("node.candidate.stale"),
                        t!("node.candidate.adopt_stale"),
                    ),
                    CandidateConfirmationReason::PrimarySelfRead => (
                        t!("node.candidate.self_read_warning"),
                        t!("node.candidate.confirm_primary_change"),
                    ),
                };
                strip.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.status.warning)
                                .child(message),
                        )
                        .child(
                            h_flex()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    action_button(
                                        SharedString::from(format!(
                                            "candidate-stale-confirm-{}",
                                            self.node.as_str()
                                        )),
                                        !self.adopting,
                                        cx,
                                    )
                                    .xsmall()
                                    .label(confirm_label)
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.confirm_stale_adoption(window, cx);
                                        },
                                    )),
                                )
                                .child(
                                    action_button(
                                        SharedString::from(format!(
                                            "candidate-stale-cancel-{}",
                                            self.node.as_str()
                                        )),
                                        true,
                                        cx,
                                    )
                                    .xsmall()
                                    .outline()
                                    .label(t!("node.candidate.cancel"))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.stale_choice = None;
                                            this.pending_confirmation = None;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        ),
                )
            })
            .when_some(self.error.clone(), |strip, error| {
                strip.child(
                    typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                        .text_color(theme.colors.status.danger)
                        .child(error),
                )
            })
    }
}

fn resolve_recommended_entity_target(
    snapshot: &project_model::SemanticSnapshot,
    node: &app::SymbolId,
    hint: Option<&(app::SymbolId, app::SymbolId)>,
) -> Option<RecommendedEntityTarget> {
    let row = snapshot.row(node.as_str())?;
    if row.generation_kind() != Some(app::GenerationKind::Image) {
        return None;
    }
    let prompt = row.generation_prompt()?;
    let desc_targets = extract_desc_entity_targets(prompt, snapshot);
    if desc_targets.len() != 1 {
        return None;
    }
    let (entity, variant) = desc_targets.into_iter().next()?;
    if let Some((hint_entity, hint_variant)) = hint
        && (hint_entity != &entity || hint_variant != &variant)
    {
        return None;
    }
    let entity_row = snapshot.row(entity.as_str())?;
    if entity_row.category() != app::SymbolCategory::Entity
        || entity_row.entity_kind() == Some(app::EntityKind::Voice)
    {
        return None;
    }
    let display_label = if variant.as_str() == "default" {
        entity_row.display_name().to_owned()
    } else {
        let variant_address = format!("{}/{}", entity.as_str(), variant.as_str());
        let variant_name = snapshot
            .row(&variant_address)
            .map(project_model::SymbolRow::display_name)
            .unwrap_or_else(|| variant.as_str());
        format!("{} · {variant_name}", entity_row.display_name())
    };
    Some(RecommendedEntityTarget {
        entity,
        variant,
        display_label,
        placement: app::EntityMediaPlacement::Append,
    })
}

fn extract_desc_entity_targets(
    prompt: &str,
    snapshot: &project_model::SemanticSnapshot,
) -> Vec<(app::SymbolId, app::SymbolId)> {
    let mut found = Vec::new();
    let mut rest = prompt;
    while let Some(at_pos) = rest.find('@') {
        let after = &rest[at_pos + 1..];
        let (token, advance) = if let Some(braced) = after.strip_prefix('{') {
            if let Some(close) = braced.find('}') {
                (&braced[..close], close + 2)
            } else {
                break;
            }
        } else {
            let token_len = after
                .find(|ch: char| {
                    !(ch.is_ascii_alphanumeric()
                        || matches!(ch, '_' | '-' | '/' | '#'))
                })
                .unwrap_or(after.len());
            (&after[..token_len], token_len)
        };
        if let Some(base) = token.strip_suffix("#desc") {
            let mut parts = base.split('/');
            if let Some(root_str) = parts.next()
                && let Ok(entity_id) = app::SymbolId::parse(root_str)
                && let Some(entity_row) = snapshot.row(entity_id.as_str())
                && entity_row.category() == app::SymbolCategory::Entity
                && entity_row.entity_kind() != Some(app::EntityKind::Voice)
            {
                let variant_str = parts.next().unwrap_or("default");
                if let Ok(variant_id) = app::SymbolId::parse(variant_str) {
                    let pair = (entity_id, variant_id);
                    if !found.contains(&pair) {
                        found.push(pair);
                    }
                }
            }
        }
        rest = &after[advance..];
    }
    found
}

pub(crate) fn entity_save_targets(
    app_state: &Entity<AppState>,
    cx: &App,
) -> Vec<RecommendedEntityTarget> {
    let Ok(snapshot) = app_state.read(cx).handle().semantic_snapshot() else {
        return Vec::new();
    };
    let core = snapshot.core();
    let mut targets = core
        .symbols()
        .filter(|variant| variant.category() == app::SymbolCategory::Variant)
        .filter_map(|variant| {
            let entity = core.row(variant.root().as_str())?;
            if entity.entity_kind() == Some(app::EntityKind::Voice) {
                return None;
            }
            let variant_id = variant.members().first()?.clone();
            let display_label = if variant_id.as_str() == "default" {
                entity.display_name().to_owned()
            } else {
                format!("{} · {}", entity.display_name(), variant.display_name())
            };
            Some(RecommendedEntityTarget {
                entity: variant.root().clone(),
                variant: variant_id,
                display_label,
                placement: app::EntityMediaPlacement::Append,
            })
        })
        .collect::<Vec<_>>();
    targets.sort_by(|left, right| left.display_label.cmp(&right.display_label));
    targets
}
