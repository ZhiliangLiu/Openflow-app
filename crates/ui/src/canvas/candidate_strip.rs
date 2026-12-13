use gpui_kit::base::{Selectable as _, h_flex, v_flex};
use gpui_kit::component::{Sizable as _, Size as ComponentSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::toast::Toast;
use crate::design::{
    HorizontalScroller, StatusBadge, StatusTone, Surface, SurfaceVariant, action_button,
    diagnostic_message, typography,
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

pub struct CandidateStrip {
    app_state: Entity<AppState>,
    node: app::SymbolId,
    candidates: Vec<app::CandidateTake>,
    selected: usize,
    phase: CandidateStripPhase,
    loading: bool,
    adopting: bool,
    stale_choice: Option<app::CandidateTakeId>,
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
                    Ok(_) => {
                        strip_state.stale_choice = None;
                        strip_state.last_adopted = Some(outcome.clone());
                        strip_state.push_adopted_toast(&strip, window, cx);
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

    fn push_adopted_toast(&self, strip: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let handle = self.app_state.read(cx).handle().clone();
        let strip = strip.clone();
        Toast::success(t!("node.candidate.adopted").into_owned())
            .id1::<Self>(SharedString::from(format!(
                "candidate-adopted-{}",
                self.node.as_str()
            )))
            .action(
                t!("node.candidate.undo").into_owned(),
                move |_window, cx| {
                    let handle = handle.clone();
                    let strip = strip.clone();
                    strip.update(cx, |strip_state, cx| {
                        strip_state.adopting = true;
                        cx.notify();
                    });
                    cx.spawn(async move |cx| {
                        let result = handle.undo_project().await;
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

    pub fn confirm_stale_adoption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            self.adopt_take_confirmed(take, false, window, cx);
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
                                        .label(t!("node.candidate.adopt"))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.adopt_clicked(index, window, cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(index, cx);
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let stale = self.stale_choice.clone();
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
            .when_some(stale, |strip, _| {
                strip.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.status.warning)
                                .child(t!("node.candidate.stale")),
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
                                    .label(t!("node.candidate.adopt_stale"))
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
