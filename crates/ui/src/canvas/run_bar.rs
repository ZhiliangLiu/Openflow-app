use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, Size as ComponentSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::candidate_strip::CandidateStrip;
use crate::design::icons::{Concept, concept};
use crate::design::{
    IconButton, InlineAlert, RollingNumber, Row, StatusBadge, StatusDot, StatusTone, Surface,
    SurfaceVariant, TextStateSwap, action_button, action_button_sized, contain_vertical_scroll,
    format_diagnostic, format_diagnostic_error, persistent_scroll_handle, typography,
};
use crate::state::{AppState, AppStateEvent};

const RUN_BAR_BODY_MAX_HEIGHT: f32 = 320.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunBarPhase {
    #[default]
    Idle,
    Planning,
    Planned,
    Running,
    Gate,
    Requote,
    Finished,
    Failed,
}

impl RunBarPhase {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Idle => "node.run_bar.state.idle",
            Self::Planning => "node.run_bar.state.planning",
            Self::Planned => "node.run_bar.state.planned",
            Self::Running => "node.run_bar.state.running",
            Self::Gate => "node.run_bar.state.gate",
            Self::Requote => "node.run_bar.state.requote",
            Self::Finished => "node.run_bar.state.finished",
            Self::Failed => "node.run_bar.state.failed",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Idle | Self::Planning | Self::Planned => StatusTone::Neutral,
            Self::Running => StatusTone::Running,
            Self::Gate | Self::Requote => StatusTone::Warning,
            Self::Finished => StatusTone::Success,
            Self::Failed => StatusTone::Danger,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunBarReason {
    Scheduled { prerequisite: bool },
    Reused,
    Locked,
    FreshOutput,
    Skipped,
    Blocked,
    WaitingUpstream,
}

impl RunBarReason {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Scheduled {
                prerequisite: false,
            } => "node.run_bar.reason.scheduled",
            Self::Scheduled { prerequisite: true } => "node.run_bar.reason.prerequisite",
            Self::Reused => "node.run_bar.reason.reused",
            Self::Locked => "node.run_bar.reason.locked",
            Self::FreshOutput => "node.run_bar.reason.fresh",
            Self::Skipped => "node.run_bar.reason.skipped",
            Self::Blocked => "node.run_bar.reason.blocked",
            Self::WaitingUpstream => "node.run_bar.reason.waiting_upstream",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Scheduled { .. } | Self::WaitingUpstream => StatusTone::Info,
            Self::Reused | Self::FreshOutput => StatusTone::Neutral,
            Self::Locked | Self::Skipped => StatusTone::Warning,
            Self::Blocked => StatusTone::Danger,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunBarEntry {
    pub node: app::SymbolId,
    pub name: SharedString,
    pub reason: RunBarReason,
    pub price: Option<SharedString>,
    price_amount: Option<f64>,
    pub waiting_for_upstream: bool,
    pub detail: Option<SharedString>,
    pub diagnostics: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunBarPlan {
    pub layers: Vec<Vec<RunBarEntry>>,
    pub skipped: Vec<RunBarEntry>,
    pub quoted: usize,
    pub unknown: usize,
    pub unavailable: usize,
}

impl RunBarPlan {
    pub fn scheduled_count(&self) -> usize {
        self.layers.iter().map(Vec::len).sum()
    }

    pub fn runnable_count(&self) -> usize {
        self.layers
            .iter()
            .flatten()
            .filter(|entry| matches!(entry.reason, RunBarReason::Scheduled { .. }))
            .count()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunBarOutcome {
    pub node: app::SymbolId,
    pub name: SharedString,
    pub disposition: app::RunDisposition,
    pub candidates: usize,
    pub adopted: bool,
    pub reason: Option<SharedString>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct OutcomeSummary {
    succeeded: usize,
    failed: usize,
    blocked: usize,
    cancelled: usize,
}

impl OutcomeSummary {
    fn from_outcomes(outcomes: &[RunBarOutcome]) -> Self {
        let mut summary = Self::default();
        for outcome in outcomes {
            match outcome.disposition {
                app::RunDisposition::Adopted
                | app::RunDisposition::Ready
                | app::RunDisposition::Reused
                | app::RunDisposition::Locked => summary.succeeded += 1,
                app::RunDisposition::Failed | app::RunDisposition::ResultUnknown => {
                    summary.failed += 1;
                }
                app::RunDisposition::Blocked => summary.blocked += 1,
                app::RunDisposition::Cancelled => summary.cancelled += 1,
                _ => summary.failed += 1,
            }
        }
        summary
    }

    fn status(self) -> (StatusTone, &'static str) {
        if self.failed == 0 && self.blocked == 0 && self.cancelled == 0 {
            (StatusTone::Success, "node.run_bar.phase.finished")
        } else if self.succeeded > 0 {
            (StatusTone::Warning, "node.run_bar.phase.partial")
        } else if self.failed > 0 {
            (StatusTone::Danger, "node.run_bar.phase.failed")
        } else if self.blocked > 0 {
            (StatusTone::Warning, "node.run_bar.phase.blocked")
        } else {
            (StatusTone::Neutral, "node.run_bar.phase.cancelled")
        }
    }

    fn detail(self) -> SharedString {
        let mut parts = vec![
            t!(
                "node.run_bar.summary.succeeded",
                count = crate::format::integer(self.succeeded as i64)
            )
            .into_owned(),
        ];
        if self.failed > 0 {
            parts.push(
                t!(
                    "node.run_bar.summary.failed",
                    count = crate::format::integer(self.failed as i64)
                )
                .into_owned(),
            );
        }
        if self.blocked > 0 {
            parts.push(
                t!(
                    "node.run_bar.summary.blocked",
                    count = crate::format::integer(self.blocked as i64)
                )
                .into_owned(),
            );
        }
        if self.cancelled > 0 {
            parts.push(
                t!(
                    "node.run_bar.summary.cancelled",
                    count = crate::format::integer(self.cancelled as i64)
                )
                .into_owned(),
            );
        }
        SharedString::from(parts.join(" · "))
    }
}

pub fn reason_label(reason: app::RunQuoteReason) -> RunBarReason {
    match reason {
        app::RunQuoteReason::Scheduled { prerequisite } => RunBarReason::Scheduled { prerequisite },
        app::RunQuoteReason::Reused { locked: true } => RunBarReason::Locked,
        app::RunQuoteReason::Reused { locked: false } => RunBarReason::Reused,
        app::RunQuoteReason::Skipped { reason } => match reason {
            app::SkipReason::Locked => RunBarReason::Locked,
            app::SkipReason::FreshOutput => RunBarReason::FreshOutput,
            _ => RunBarReason::Skipped,
        },
        _ => RunBarReason::Skipped,
    }
}

pub fn plan_view(quote: &app::RunQuote, app_state: &AppState) -> RunBarPlan {
    let snapshot = app_state.semantic_snapshot();
    let name = |node: &app::NodeKey| {
        snapshot
            .and_then(|snapshot| {
                snapshot
                    .core()
                    .row_in_scope(node.scope(), node.id().as_str())
            })
            .map(|row| SharedString::from(row.display_name().to_owned()))
            .unwrap_or_else(|| SharedString::from(node.id().as_str().to_owned()))
    };
    let mut scheduled: BTreeMap<app::NodeKey, RunBarEntry> = BTreeMap::new();
    let mut plan = RunBarPlan::default();
    for entry in quote.entries() {
        let waiting_for_upstream = matches!(entry.quote(), app::RunQuoteState::PendingUpstream);
        let has_error = entry.diagnostics().iter().any(|diagnostic| diagnostic.has_error());
        let reason = match reason_label(entry.reason()) {
            RunBarReason::Scheduled { .. } if has_error && waiting_for_upstream => {
                RunBarReason::WaitingUpstream
            }
            RunBarReason::Scheduled { .. } if has_error => RunBarReason::Blocked,
            reason => reason,
        };
        let provider_price = entry.quote().price();
        let price = provider_price.map(|price| SharedString::from(price.price.clone()));
        let price_amount = provider_price.and_then(|price| price.total_amount);
        let detail = entry
            .diagnostics()
            .iter()
            .find(|diagnostic| diagnostic.has_error())
            .or_else(|| entry.diagnostics().first())
            .map(format_diagnostic);
        let row = RunBarEntry {
            node: entry.node().id().clone(),
            name: name(entry.node()),
            reason,
            price,
            price_amount,
            waiting_for_upstream,
            detail: detail.map(SharedString::from),
            diagnostics: entry.diagnostics().len(),
        };
        match reason {
            RunBarReason::Scheduled { .. }
            | RunBarReason::Blocked
            | RunBarReason::WaitingUpstream => {
                scheduled.insert(entry.node().clone(), row);
            }
            RunBarReason::Locked
            | RunBarReason::Reused
            | RunBarReason::FreshOutput
            | RunBarReason::Skipped => {
                if !entry.diagnostics().is_empty() {
                    plan.unavailable = plan.unavailable.saturating_add(1);
                }
                plan.skipped.push(row);
            }
        }
    }
    for layer in quote.layers() {
        let mut rows = Vec::new();
        for node in layer {
            if let Some(entry) = scheduled.remove(node) {
                if entry.price.is_some() {
                    plan.quoted = plan.quoted.saturating_add(1);
                } else {
                    plan.unknown = plan.unknown.saturating_add(1);
                }
                if entry.diagnostics > 0 {
                    plan.unavailable = plan.unavailable.saturating_add(1);
                }
                rows.push(entry);
            }
        }
        plan.layers.push(rows);
    }
    plan
}

pub struct RunBarGate {
    approval: app::ApprovalId,
    layer: usize,
    strips: Vec<Entity<CandidateStrip>>,
}

impl RunBarGate {
    pub fn layer(&self) -> usize {
        self.layer
    }

    pub fn approval(&self) -> &app::ApprovalId {
        &self.approval
    }

    pub fn strips(&self) -> &[Entity<CandidateStrip>] {
        &self.strips
    }
}

pub struct RunBarRequote {
    approval: app::ApprovalId,
    quote: app::RunQuote,
}

impl RunBarRequote {
    pub fn approval(&self) -> &app::ApprovalId {
        &self.approval
    }

    pub fn quote(&self) -> &app::RunQuote {
        &self.quote
    }
}

type LocateHandler = Rc<dyn Fn(&app::SymbolId, &mut Window, &mut App)>;

pub fn scheduled_for_run(layers: &[Vec<app::NodeKey>], node: &app::SymbolId) -> bool {
    layers
        .iter()
        .flatten()
        .any(|scheduled| scheduled.id() == node)
}

fn scheduled_after_layer(layers: &[Vec<app::NodeKey>], layer: usize) -> Vec<app::SymbolId> {
    layers
        .iter()
        .skip(layer.saturating_add(1))
        .flatten()
        .map(|node| node.id().clone())
        .collect()
}

pub struct RunBar {
    app_state: Entity<AppState>,
    targets: Vec<app::NodeKey>,
    phase: RunBarPhase,
    quote: Option<app::RunQuote>,
    plan: Option<RunBarPlan>,
    task: Option<app::TaskId>,
    active_nodes: Vec<app::SymbolId>,
    paused_nodes: Vec<app::SymbolId>,
    gate: Option<RunBarGate>,
    requote: Option<RunBarRequote>,
    outcomes: Vec<RunBarOutcome>,
    error: Option<SharedString>,
    last_mode: app::CascadeMode,
    plan_generation: u64,
    locate: Option<LocateHandler>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
    _observed: Subscription,
}

impl RunBar {
    pub fn new(app_state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::TasksUpdated | AppStateEvent::PendingInteractionsUpdated => {
                    this.sync_pending(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectChanged => {
                    this.plan_generation = this.plan_generation.wrapping_add(1);
                    this.targets.clear();
                    this.phase = RunBarPhase::Idle;
                    this.quote = None;
                    this.plan = None;
                    this.outcomes.clear();
                    this.gate = None;
                    this.requote = None;
                    this.task = None;
                    this.active_nodes.clear();
                    this.paused_nodes.clear();
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        let observed = cx.observe(&app_state, |this, _, cx| {
            this.sync_pending(cx);
            cx.notify();
        });
        Self {
            app_state,
            targets: Vec::new(),
            phase: RunBarPhase::Idle,
            quote: None,
            plan: None,
            task: None,
            active_nodes: Vec::new(),
            paused_nodes: Vec::new(),
            gate: None,
            requote: None,
            outcomes: Vec::new(),
            error: None,
            last_mode: app::CascadeMode::Automatic,
            plan_generation: 0,
            locate: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
            _observed: observed,
        }
    }

    pub fn phase(&self) -> RunBarPhase {
        self.phase
    }

    pub fn plan_view(&self) -> Option<&RunBarPlan> {
        self.plan.as_ref()
    }

    pub fn quote(&self) -> Option<&app::RunQuote> {
        self.quote.as_ref()
    }

    pub fn task_id(&self) -> Option<&app::TaskId> {
        self.task.as_ref()
    }

    pub fn node_is_generating(&self, node: &app::SymbolId) -> bool {
        self.phase == RunBarPhase::Running && self.active_nodes.contains(node)
    }

    pub fn node_is_active(&self, node: &app::SymbolId) -> bool {
        match self.phase {
            RunBarPhase::Planning => self.targets.iter().any(|key| key.id() == node),
            RunBarPhase::Running | RunBarPhase::Gate | RunBarPhase::Requote => self
                .quote
                .as_ref()
                .is_some_and(|quote| scheduled_for_run(quote.layers(), node)),
            RunBarPhase::Idle
            | RunBarPhase::Planned
            | RunBarPhase::Finished
            | RunBarPhase::Failed => false,
        }
    }

    pub fn gate(&self) -> Option<&RunBarGate> {
        self.gate.as_ref()
    }

    pub fn requote(&self) -> Option<&RunBarRequote> {
        self.requote.as_ref()
    }

    pub fn outcomes(&self) -> &[RunBarOutcome] {
        &self.outcomes
    }

    pub fn last_error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub fn last_mode(&self) -> app::CascadeMode {
        self.last_mode
    }

    pub fn set_locate_handler(
        &mut self,
        handler: impl Fn(&app::SymbolId, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.locate = Some(Rc::new(handler));
        cx.notify();
    }

    pub fn set_targets(&mut self, targets: Vec<app::NodeKey>, cx: &mut Context<Self>) {
        if self.targets == targets {
            return;
        }
        self.targets = targets;
        if matches!(
            self.phase,
            RunBarPhase::Idle | RunBarPhase::Planning | RunBarPhase::Planned | RunBarPhase::Failed
        ) {
            self.clear_generation_tasks(cx);
            self.plan_generation = self.plan_generation.wrapping_add(1);
            self.quote = None;
            self.plan = None;
            self.outcomes.clear();
            self.gate = None;
            self.requote = None;
            self.task = None;
            self.active_nodes.clear();
            self.paused_nodes.clear();
            self.phase = RunBarPhase::Idle;
            self.error = None;
        }
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.phase,
            RunBarPhase::Planned | RunBarPhase::Finished | RunBarPhase::Failed
        ) {
            return;
        }
        self.clear_generation_tasks(cx);
        self.paused_nodes.clear();
        self.plan_generation = self.plan_generation.wrapping_add(1);
        self.phase = RunBarPhase::Idle;
        self.quote = None;
        self.plan = None;
        self.outcomes.clear();
        self.error = None;
        self.gate = None;
        self.requote = None;
        self.task = None;
        cx.notify();
    }

    pub fn plan(&mut self, cx: &mut Context<Self>) {
        if self.targets.is_empty() {
            self.error = Some(t!("node.run_bar.no_targets").into_owned().into());
            cx.notify();
            return;
        }
        self.plan_generation = self.plan_generation.wrapping_add(1);
        let generation = self.plan_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let targets = self.targets.clone();
        self.phase = RunBarPhase::Planning;
        self.error = None;
        self.quote = None;
        self.plan = None;
        self.gate = None;
        self.requote = None;
        self.outcomes.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = crate::state::runtime::run_task(handle.plan_semantic_run(targets));
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
            if let Err(error) = this.update(cx, |bar, cx| {
                if bar.plan_generation != generation {
                    return;
                }
                match result {
                    Ok(quote) => {
                        let plan = plan_view(&quote, bar.app_state.read(cx));
                        bar.quote = Some(quote);
                        bar.plan = Some(plan);
                        bar.phase = RunBarPhase::Planned;
                    }
                    Err(error) => bar.fail(error, cx),
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "run bar planning update failed");
            }
        })
        .detach();
    }

    pub fn retry_failed(&mut self, cx: &mut Context<Self>) {
        let targets = retryable_targets(&self.outcomes);
        if targets.is_empty() {
            return;
        }
        self.targets = targets
            .into_iter()
            .map(|node| self.app_state.read(cx).node_key(&node))
            .collect();
        self.plan(cx);
    }

    pub fn start_automatic(&mut self, cx: &mut Context<Self>) {
        self.start(app::CascadeMode::Automatic, cx);
    }

    pub fn start_step_gate(&mut self, cx: &mut Context<Self>) {
        self.start(app::CascadeMode::StepWithGate, cx);
    }

    pub fn start(&mut self, mode: app::CascadeMode, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let Some(quote) = self.quote.clone() else {
            self.error = Some(t!("node.run_bar.no_quote").into_owned().into());
            cx.notify();
            return;
        };
        let scheduled_nodes = quote
            .layers()
            .iter()
            .flatten()
            .map(|node| node.id().clone())
            .collect::<Vec<_>>();
        let handle = self.app_state.read(cx).handle().clone();
        match handle.run_semantic_plan(quote, mode) {
            Ok(task) => {
                let task_id = task.id().clone();
                self.task = Some(task_id.clone());
                self.last_mode = mode;
                self.phase = RunBarPhase::Running;
                self.outcomes.clear();
                self.gate = None;
                self.requote = None;
                self.paused_nodes.clear();
                self.error = None;
                self.register_generation_tasks(scheduled_nodes, cx);
                cx.notify();
                let receiver = crate::state::runtime::run_task(Ok(task));
                cx.spawn(async move |this, cx| {
                    let result = receiver
                        .await
                        .unwrap_or_else(|_| Err(crate::state::runtime::runtime_unavailable()));
                    if let Err(error) = this.update(cx, |bar, cx| {
                        if bar.task.as_ref() != Some(&task_id) {
                            return;
                        }
                        match result {
                            Ok(summary) => bar.finish(summary, cx),
                            Err(error) => {
                                if error.code().as_str() == "app.cancelled" {
                                    bar.clear_generation_tasks(cx);
                                    bar.paused_nodes.clear();
                                    bar.error = None;
                                    bar.gate = None;
                                    bar.requote = None;
                                    bar.phase = RunBarPhase::Idle;
                                } else {
                                    bar.fail(error, cx);
                                }
                            }
                        }
                        bar.task = None;
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?error, "run bar execution update failed");
                    }
                })
                .detach();
            }
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.cancel(&task) {
            self.error = Some(error_message(&error));
        }
        cx.notify();
    }

    fn register_generation_tasks(&mut self, nodes: Vec<app::SymbolId>, cx: &mut Context<Self>) {
        self.active_nodes = nodes;
        if self.active_nodes.is_empty() {
            return;
        }
        let Some(task) = self.task.clone() else {
            self.active_nodes.clear();
            return;
        };
        let nodes = self.active_nodes.clone();
        self.app_state.update(cx, |state, cx| {
            for node in &nodes {
                state.register_generation_task(node.clone(), task.clone(), cx);
            }
        });
    }

    fn clear_generation_nodes(&self, nodes: &[app::SymbolId], cx: &mut Context<Self>) {
        if nodes.is_empty() {
            return;
        }
        let Some(task) = self.task.clone() else {
            return;
        };
        self.app_state.update(cx, |state, cx| {
            for node in nodes {
                state.clear_generation_task(node, &task, cx);
            }
        });
    }

    fn clear_generation_tasks(&mut self, cx: &mut Context<Self>) {
        let nodes = std::mem::take(&mut self.active_nodes);
        self.clear_generation_nodes(&nodes, cx);
    }

    fn pause_generation_tasks(&mut self, cx: &mut Context<Self>) -> Vec<app::SymbolId> {
        let nodes = std::mem::take(&mut self.active_nodes);
        self.clear_generation_nodes(&nodes, cx);
        nodes
    }

    fn nodes_after_layer(&self, layer: usize) -> Vec<app::SymbolId> {
        self.quote.as_ref().map_or_else(Vec::new, |quote| {
            scheduled_after_layer(quote.layers(), layer)
        })
    }

    fn key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
            return;
        }
        if matches!(
            self.phase,
            RunBarPhase::Planned | RunBarPhase::Finished | RunBarPhase::Failed
        ) {
            cx.stop_propagation();
            self.dismiss(cx);
        }
    }

    fn finish(&mut self, summary: app::RunSummary, cx: &mut Context<Self>) {
        self.clear_generation_tasks(cx);
        self.paused_nodes.clear();
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        self.outcomes = summary
            .outcomes()
            .iter()
            .map(|outcome| {
                let name = snapshot
                    .as_ref()
                    .and_then(|snapshot| {
                        snapshot
                            .core()
                            .row_in_scope(outcome.node().scope(), outcome.node().id().as_str())
                    })
                    .map(|row| SharedString::from(row.display_name().to_owned()))
                    .unwrap_or_else(|| {
                        SharedString::from(outcome.node().id().as_str().to_owned())
                    });
                RunBarOutcome {
                    node: outcome.node().id().clone(),
                    name,
                    disposition: outcome.disposition(),
                    candidates: outcome.candidates().len(),
                    adopted: outcome.adopted().is_some(),
                    reason: outcome_reason(outcome.disposition(), outcome.diagnostics()),
                }
            })
            .collect();
        self.phase = RunBarPhase::Finished;
        self.gate = None;
        self.requote = None;
    }

    fn fail(&mut self, error: app::AppError, cx: &mut Context<Self>) {
        self.clear_generation_tasks(cx);
        self.paused_nodes.clear();
        self.error = Some(error_message(&error));
        self.phase = RunBarPhase::Failed;
        self.gate = None;
        self.requote = None;
        cx.notify();
    }

    pub fn continue_gate(&mut self, cx: &mut Context<Self>) {
        let Some(gate) = self.gate.take() else {
            return;
        };
        let next_nodes = self.nodes_after_layer(gate.layer);
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.answer_approval(gate.approval, app::ApprovalDecision::Approve) {
            self.fail(error, cx);
            return;
        }
        self.phase = RunBarPhase::Running;
        self.register_generation_tasks(next_nodes, cx);
        cx.notify();
    }

    pub fn cancel_gate(&mut self, cx: &mut Context<Self>) {
        let Some(gate) = self.gate.take() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.answer_approval(gate.approval, app::ApprovalDecision::Abort) {
            self.fail(error, cx);
            return;
        }
        self.paused_nodes.clear();
        self.phase = RunBarPhase::Running;
        cx.notify();
    }

    pub fn confirm_requote(&mut self, cx: &mut Context<Self>) {
        let Some(requote) = self.requote.take() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.answer_approval(requote.approval, app::ApprovalDecision::Approve)
        {
            self.fail(error, cx);
            return;
        }
        self.quote = Some(requote.quote);
        self.phase = RunBarPhase::Running;
        let nodes = std::mem::take(&mut self.paused_nodes);
        self.register_generation_tasks(nodes, cx);
        cx.notify();
    }

    pub fn cancel_requote(&mut self, cx: &mut Context<Self>) {
        let Some(requote) = self.requote.take() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.answer_approval(requote.approval, app::ApprovalDecision::Abort) {
            self.fail(error, cx);
            return;
        }
        self.paused_nodes.clear();
        self.phase = RunBarPhase::Running;
        cx.notify();
    }

    fn sync_pending(&mut self, cx: &mut Context<Self>) {
        let quote = self.quote.as_ref().map(|quote| quote.id().clone());
        let Some(quote_id) = quote else {
            return;
        };
        let approvals = self.app_state.read(cx).approvals().to_vec();
        let gate = approvals
            .iter()
            .find_map(|pending| match pending.request() {
                app::ApprovalRequest::SemanticGenerationGate {
                    quote,
                    layer,
                    candidates,
                } if quote == &quote_id => Some((pending.id().clone(), *layer, candidates.clone())),
                _ => None,
            });
        let requote = approvals
            .iter()
            .find_map(|pending| match pending.request() {
                app::ApprovalRequest::SemanticGenerationRequote { quote }
                    if quote.id() == &quote_id =>
                {
                    Some((pending.id().clone(), quote.clone()))
                }
                _ => None,
            });
        if let Some((approval, layer, candidates)) = gate {
            if self
                .gate
                .as_ref()
                .is_none_or(|gate| gate.approval != approval)
            {
                self.clear_generation_tasks(cx);
                let strips = self.gate_strips(&candidates, cx);
                self.gate = Some(RunBarGate {
                    approval,
                    layer,
                    strips,
                });
                self.phase = RunBarPhase::Gate;
                cx.notify();
            }
        } else if self.gate.is_some() && requote.is_none() {
            let layer = self.gate.as_ref().map(|gate| gate.layer);
            self.gate = None;
            if self.phase == RunBarPhase::Gate {
                self.phase = RunBarPhase::Running;
                if let Some(layer) = layer {
                    let next_nodes = self.nodes_after_layer(layer);
                    self.register_generation_tasks(next_nodes, cx);
                }
            }
            cx.notify();
        }
        if let Some((approval, quote)) = requote {
            if self
                .requote
                .as_ref()
                .is_none_or(|requote| requote.approval != approval)
            {
                self.requote = Some(RunBarRequote { approval, quote });
                self.phase = RunBarPhase::Requote;
                let nodes = self.pause_generation_tasks(cx);
                if !nodes.is_empty() {
                    self.paused_nodes = nodes;
                }
                cx.notify();
            }
        } else if let Some(previous) = self.requote.take() {
            if self.phase == RunBarPhase::Requote {
                self.quote = Some(previous.quote);
                self.phase = RunBarPhase::Running;
                let nodes = std::mem::take(&mut self.paused_nodes);
                self.register_generation_tasks(nodes, cx);
            } else {
                self.paused_nodes.clear();
            }
            cx.notify();
        }
    }

    fn gate_strips(
        &self,
        candidates: &[app::CandidateTake],
        cx: &mut Context<Self>,
    ) -> Vec<Entity<CandidateStrip>> {
        let mut grouped: BTreeMap<app::NodeKey, Vec<app::CandidateTake>> = BTreeMap::new();
        for take in candidates {
            grouped
                .entry(take.node().clone())
                .or_default()
                .push(take.clone());
        }
        grouped
            .into_iter()
            .map(|(node, takes)| {
                let strip = cx.new(|cx| CandidateStrip::new(self.app_state.clone(), node, cx));
                strip.update(cx, |strip, cx| strip.ingest(takes, cx));
                strip
            })
            .collect()
    }

    fn task_progress(&self, cx: &App) -> Option<(SharedString, Option<f32>)> {
        let task = self.task.as_ref()?;
        let snapshot = self
            .app_state
            .read(cx)
            .tasks()
            .iter()
            .find(|snapshot| snapshot.id() == task)?;
        let progress = snapshot.progress().and_then(|progress| {
            let completed = progress.completed()?;
            let total = progress.total()?;
            (total > 0).then(|| (completed as f32 / total as f32).clamp(0.0, 1.0))
        });
        let label = match snapshot.state() {
            app::TaskState::Queued => t!("node.run_bar.task.queued").into_owned(),
            app::TaskState::Running => t!("node.run_bar.task.running").into_owned(),
            _ => t!("node.run_bar.task.settling").into_owned(),
        };
        Some((SharedString::from(label), progress))
    }
}

impl RunBar {
    fn outcome_row(&self, outcome: &RunBarOutcome, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let reason_color = disposition_reason_tone(outcome.disposition).color(theme);
        let locate = self.locate.clone();
        let node = outcome.node.clone();
        let locate_hint = t!("node.run_bar.locate_hint").into_owned();
        let tooltip = match outcome.reason.clone() {
            Some(reason) if self.locate.is_some() => {
                Some(SharedString::from(format!("{reason} · {locate_hint}")))
            }
            Some(reason) => Some(reason),
            None if self.locate.is_some() => Some(SharedString::from(locate_hint)),
            None => None,
        };
        let row = Row::new(ElementId::Name(
            format!("run-bar-outcome-{}", outcome.node.as_str()).into(),
        ))
        .with_size(ComponentSize::Small)
        .multiline()
        .label(outcome.name.clone())
        .hide_label()
        .trailing(StatusBadge::new(
            disposition_tone(outcome.disposition),
            disposition_label(outcome.disposition),
        ))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    typography(
                        div().min_w_0().truncate(),
                        TypographyRole::Body,
                        ComponentSize::Small,
                        cx,
                    )
                    .child(outcome.name.clone()),
                )
                .when_some(outcome.reason.clone(), |column, reason| {
                    column.child(
                        typography(
                            div().truncate(),
                            TypographyRole::Caption,
                            ComponentSize::Small,
                            cx,
                        )
                        .text_color(reason_color)
                        .child(reason),
                    )
                }),
        )
        .when_some(locate, |row, locate| {
            row.on_click(move |_, window, cx| locate(&node, window, cx))
        });
        div()
            .id(ElementId::Name(
                format!("run-bar-outcome-hover-{}", outcome.node.as_str()).into(),
            ))
            .w_full()
            .min_w_0()
            .when_some(tooltip, move |wrapper, tooltip| {
                wrapper.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .child(row)
            .into_any_element()
    }

    fn entry_row(&self, entry: &RunBarEntry, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let reason = t!(entry.reason.label_key()).into_owned();
        let blocked = matches!(entry.reason, RunBarReason::Blocked);
        let reason_color = if blocked {
            theme.colors.status.danger
        } else {
            theme.colors.text.muted
        };
        let locate = self.locate.clone();
        let node = entry.node.clone();
        h_flex()
            .id(ElementId::Name(
                format!("run-bar-entry-{}", entry.node.as_str()).into(),
            ))
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(theme.style.space.control_gap)
            .when_some(locate, |row, locate| {
                row.on_click(move |_, window, cx| locate(&node, window, cx))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        typography(
                            div().truncate(),
                            TypographyRole::Body,
                            ComponentSize::Small,
                            cx,
                        )
                        .child(entry.name.clone()),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(reason_color)
                            .child(reason),
                    )
                    .when_some(entry.detail.clone(), |column, detail| {
                        column.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(reason_color)
                                .child(detail),
                        )
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .when_some(entry.price.clone(), |row, price| {
                        let number = RollingNumber::new(
                            ElementId::Name(
                                format!("run-bar-entry-price-{}", entry.node.as_str()).into(),
                            ),
                            price,
                        )
                        .size(ComponentSize::Small)
                        .text_color(theme.colors.text.secondary);
                        row.child(match entry.price_amount {
                            Some(amount) => number.value(amount),
                            None => number,
                        })
                    })
                    .when(entry.waiting_for_upstream, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(t!("node.run_bar.cost.pending")),
                        )
                    })
                    .when(entry.diagnostics > 0, |row| {
                        row.child(StatusBadge::new(
                            StatusTone::Danger,
                            t!(
                                "node.run_bar.diagnostics",
                                count = crate::format::integer(entry.diagnostics as i64)
                            ),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn plan_body(&self, plan: &RunBarPlan, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .children(plan.layers.iter().enumerate().map(|(index, layer)| {
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .w_full()
                    .min_w_0()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(
                                typography(
                                    div(),
                                    TypographyRole::Caption,
                                    ComponentSize::Small,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(t!(
                                    "node.run_bar.layer",
                                    layer = crate::format::integer(index as i64 + 1),
                                    count = crate::format::integer(layer.len() as i64)
                                )),
                            )
                            .children(layer.iter().map(|entry| self.entry_row(entry, cx))),
                    )
                    .into_any_element()
            }))
            .when(!plan.skipped.is_empty(), |body| {
                body.child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .w_full()
                        .min_w_0()
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.secondary)
                                    .child(t!(
                                        "node.run_bar.skipped",
                                        count = crate::format::integer(plan.skipped.len() as i64)
                                    )),
                                )
                                .children(
                                    plan.skipped.iter().map(|entry| self.entry_row(entry, cx)),
                                ),
                        ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::Caption, ComponentSize::Small, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!(
                                "node.run_bar.cost.summary",
                                quoted = crate::format::integer(plan.quoted as i64),
                                unknown = crate::format::integer(plan.unknown as i64)
                            )),
                    )
                    .when(plan.unavailable > 0, |row| {
                        row.child(StatusBadge::new(
                            StatusTone::Danger,
                            t!(
                                "node.run_bar.unavailable",
                                count = crate::format::integer(plan.unavailable as i64)
                            ),
                        ))
                    }),
            )
            .into_any_element()
    }
}

impl Render for RunBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let planned_body = self
            .phase
            .eq(&RunBarPhase::Planned)
            .then(|| self.plan.as_ref().map(|plan| self.plan_body(plan, cx)))
            .flatten();
        let planned_can_run = self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.runnable_count() > 0);
        let blocked_hint =
            SharedString::from(t!("node.run_bar.blocked_hint").into_owned());
        let requote_body = self.requote.as_ref().map(|requote| {
            let requoted = plan_view(&requote.quote, self.app_state.read(cx));
            (requoted.scheduled_count(), self.plan_body(&requoted, cx))
        });
        let progress = self.task_progress(cx);
        let summary = OutcomeSummary::from_outcomes(&self.outcomes);
        let (status_tone, status_key) = match self.phase {
            RunBarPhase::Finished => summary.status(),
            _ => (self.phase.tone(), self.phase.label_key()),
        };
        let summary_detail = summary.detail();
        let has_retryable = !retryable_targets(&self.outcomes).is_empty();
        let outcomes = self
            .outcomes
            .iter()
            .map(|outcome| self.outcome_row(outcome, cx))
            .collect::<Vec<_>>();
        div()
            .id("semantic-run-bar")
            .test_support()
            .key_context("RunBar")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .when(self.phase == RunBarPhase::Idle, |bar| {
                bar.max_w(theme.style.layout.dialog_sm)
            })
            .when(self.phase != RunBarPhase::Idle, |bar| {
                bar.w(theme.style.layout.dialog_sm).max_w_full()
            })
            .min_w_0()
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Floating)
                    .w_full()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme.style.space.control_gap)
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .items_center()
                                            .gap(theme.style.space.control_gap)
                                            .child(StatusDot::new(status_tone))
                                            .child(
                                                TextStateSwap::new("run-bar-phase", t!(status_key))
                                                    .text_color(theme.colors.text.secondary)
                                                    .reserve(
                                                        [
                                                            RunBarPhase::Idle,
                                                            RunBarPhase::Planning,
                                                            RunBarPhase::Planned,
                                                            RunBarPhase::Running,
                                                            RunBarPhase::Gate,
                                                            RunBarPhase::Requote,
                                                            RunBarPhase::Finished,
                                                            RunBarPhase::Failed,
                                                        ]
                                                        .map(|phase| {
                                                            t!(phase.label_key()).into_owned()
                                                        })
                                                        .into_iter()
                                                        .chain([
                                                            t!("node.run_bar.phase.finished")
                                                                .into_owned(),
                                                            t!("node.run_bar.phase.failed")
                                                                .into_owned(),
                                                            t!("node.run_bar.phase.partial")
                                                                .into_owned(),
                                                            t!("node.run_bar.phase.blocked")
                                                                .into_owned(),
                                                            t!("node.run_bar.phase.cancelled")
                                                                .into_owned(),
                                                        ]),
                                                    ),
                                            )
                                            .when(self.phase == RunBarPhase::Idle, |row| {
                                                row.child(
                                                    typography(
                                                        div().min_w_0().truncate(),
                                                        TypographyRole::Metadata,
                                                        ComponentSize::Small,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.muted)
                                                    .child(format!(
                                                        "· {}",
                                                        t!(
                                                            "node.run_bar.targets",
                                                            count = crate::format::integer(
                                                                self.targets.len() as i64
                                                            )
                                                        )
                                                    )),
                                                )
                                            }),
                                    )
                                    .when(self.phase == RunBarPhase::Idle, |row| {
                                        row.child(
                                            action_button(
                                                "run-bar-plan",
                                                !self.targets.is_empty(),
                                                cx,
                                            )
                                            .label(t!("node.run_bar.plan"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.plan(cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .when(
                                        matches!(
                                            self.phase,
                                            RunBarPhase::Planned
                                                | RunBarPhase::Finished
                                                | RunBarPhase::Failed
                                        ),
                                        |row| {
                                            row.child(
                                                IconButton::new(
                                                    "run-bar-dismiss",
                                                    Icon::new(concept(Concept::Close)),
                                                    t!("node.run_bar.dismiss"),
                                                )
                                                .with_size(ComponentSize::Small)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.dismiss(cx);
                                                })),
                                            )
                                        },
                                    ),
                            )
                            .when(self.phase == RunBarPhase::Planning, |bar| {
                                bar.child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("node.run_bar.planning")),
                                )
                            })
                            .when_some(planned_body, |bar, body| {
                                bar.child(scrollable_body("run-bar-plan-scroll", body, window, cx))
                            })
                            .when(self.phase == RunBarPhase::Planned, |bar| {
                                let automatic = action_button_sized(
                                    "run-bar-automatic",
                                    planned_can_run,
                                    ComponentSize::Small,
                                    cx,
                                )
                                .label(t!("node.run_bar.automatic"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_automatic(cx);
                                }));
                                let automatic = if planned_can_run {
                                    automatic
                                } else {
                                    automatic.tooltip(blocked_hint.clone())
                                };
                                let step = action_button_sized(
                                    "run-bar-step",
                                    planned_can_run,
                                    ComponentSize::Small,
                                    cx,
                                )
                                .label(t!("node.run_bar.step"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_step_gate(cx);
                                }));
                                let step = if planned_can_run {
                                    step
                                } else {
                                    step.tooltip(blocked_hint.clone())
                                };
                                bar.child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap(theme.style.space.control_gap)
                                        .child(automatic)
                                        .child(step),
                                )
                            })
                            .when(self.phase == RunBarPhase::Running, |bar| {
                                bar.child(
                                    v_flex()
                                        .w_full()
                                        .min_w_0()
                                        .gap(theme.style.space.control_gap)
                                        .when_some(progress, |panel, (label, progress)| {
                                            panel
                                                .child(
                                                    typography(
                                                        div(),
                                                        TypographyRole::Caption,
                                                        ComponentSize::Small,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.secondary)
                                                    .child(label),
                                                )
                                                .when_some(progress, |panel, progress| {
                                                    let percent = (progress * 100.0).round() as u32;
                                                    panel.child(
                                                        RollingNumber::new(
                                                            "run-bar-progress",
                                                            t!(
                                                                "node.run_bar.progress",
                                                                percent = crate::format::percentage(
                                                                    percent
                                                                )
                                                            ),
                                                        )
                                                        .value(f64::from(percent))
                                                        .reserve(t!(
                                                            "node.run_bar.progress",
                                                            percent =
                                                                crate::format::percentage(100)
                                                        ))
                                                        .size(ComponentSize::Small)
                                                        .text_color(theme.colors.text.muted),
                                                    )
                                                })
                                        })
                                        .child(
                                            action_button_sized(
                                                "run-bar-cancel",
                                                true,
                                                ComponentSize::Small,
                                                cx,
                                            )
                                            .danger()
                                            .label(t!("node.run_bar.cancel"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.cancel(cx);
                                                }),
                                            ),
                                        ),
                                )
                            })
                            .when(self.phase == RunBarPhase::Gate, |bar| {
                                bar.when_some(self.gate.as_ref(), |bar, gate| {
                                    bar.child(
                                        typography(
                                            div(),
                                            TypographyRole::Caption,
                                            ComponentSize::Small,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.secondary)
                                        .child(t!(
                                            "node.run_bar.gate",
                                            layer = crate::format::integer(gate.layer as i64 + 1)
                                        )),
                                    )
                                    .child(scrollable_body(
                                        "run-bar-gate-scroll",
                                        v_flex()
                                            .w_full()
                                            .min_w_0()
                                            .gap(theme.style.space.control_gap)
                                            .children(
                                                gate.strips
                                                    .iter()
                                                    .map(|strip| strip.clone().into_any_element()),
                                            )
                                            .into_any_element(),
                                        window,
                                        cx,
                                    ))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap(theme.style.space.control_gap)
                                            .child(
                                                action_button_sized(
                                                    "run-bar-gate-continue",
                                                    true,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .label(t!("node.run_bar.continue"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.continue_gate(cx);
                                                })),
                                            )
                                            .child(
                                                action_button_sized(
                                                    "run-bar-gate-cancel",
                                                    true,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .label(t!("node.run_bar.cancel"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.cancel_gate(cx);
                                                })),
                                            ),
                                    )
                                })
                            })
                            .when(self.phase == RunBarPhase::Requote, |bar| {
                                bar.when_some(requote_body, |bar, (count, body)| {
                                    bar.child(
                                        InlineAlert::new(
                                            "run-bar-requote",
                                            t!("node.run_bar.requote_title"),
                                        )
                                        .tone(StatusTone::Warning)
                                        .detail(t!(
                                            "node.run_bar.requote_detail",
                                            count = crate::format::integer(count as i64)
                                        )),
                                    )
                                    .child(scrollable_body("run-bar-plan-scroll", body, window, cx))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap(theme.style.space.control_gap)
                                            .child(
                                                action_button_sized(
                                                    "run-bar-requote-confirm",
                                                    true,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .label(t!("node.run_bar.requote_confirm"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.confirm_requote(cx);
                                                })),
                                            )
                                            .child(
                                                action_button_sized(
                                                    "run-bar-requote-cancel",
                                                    true,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .label(t!("node.run_bar.cancel"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.cancel_requote(cx);
                                                })),
                                            ),
                                    )
                                })
                            })
                            .when(self.phase == RunBarPhase::Finished, |bar| {
                                bar.child(
                                    typography(
                                        div(),
                                        TypographyRole::Caption,
                                        ComponentSize::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.secondary)
                                    .child(summary_detail.clone()),
                                )
                                .child(scrollable_body(
                                    "run-bar-outcomes-scroll",
                                    v_flex()
                                        .w_full()
                                        .min_w_0()
                                        .gap(theme.style.space.control_gap)
                                        .children(outcomes)
                                        .into_any_element(),
                                    window,
                                    cx,
                                ))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap(theme.style.space.control_gap)
                                        .when(has_retryable, |row| {
                                            row.child(
                                                action_button_sized(
                                                    "run-bar-retry-failed",
                                                    true,
                                                    ComponentSize::Small,
                                                    cx,
                                                )
                                                .label(t!("node.run_bar.retry_failed"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.retry_failed(cx);
                                                })),
                                            )
                                        })
                                        .child(
                                            action_button_sized(
                                                "run-bar-close",
                                                true,
                                                ComponentSize::Small,
                                                cx,
                                            )
                                            .label(t!("node.run_bar.dismiss"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.dismiss(cx);
                                                }),
                                            ),
                                        ),
                                )
                            })
                            .when_some(self.error.clone(), |bar, error| {
                                bar.child(
                                    InlineAlert::new("run-bar-error", error)
                                        .tone(StatusTone::Danger),
                                )
                            }),
                    ),
            )
    }
}

fn scrollable_body(
    id: &'static str,
    body: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let scroll = persistent_scroll_handle((ElementId::from(id), "scroll-handle"), window, cx);
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .max_h(px(RUN_BAR_BODY_MAX_HEIGHT))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .on_scroll({
            let scroll = scroll.clone();
            move |event, window, cx| contain_vertical_scroll(&scroll, event, window, cx)
        })
        .child(body)
        .into_any_element()
}

fn disposition_label(disposition: app::RunDisposition) -> SharedString {
    let key = match disposition {
        app::RunDisposition::Reused => "node.run_bar.outcome.reused",
        app::RunDisposition::Locked => "node.run_bar.outcome.locked",
        app::RunDisposition::Blocked => "node.run_bar.outcome.blocked",
        app::RunDisposition::Ready => "node.run_bar.outcome.ready",
        app::RunDisposition::Adopted => "node.run_bar.outcome.adopted",
        app::RunDisposition::Failed => "node.run_bar.outcome.failed",
        app::RunDisposition::Cancelled => "node.run_bar.outcome.cancelled",
        app::RunDisposition::ResultUnknown => "node.run_bar.outcome.unknown",
        _ => "node.run_bar.outcome.unknown",
    };
    t!(key).into_owned().into()
}

fn disposition_tone(disposition: app::RunDisposition) -> StatusTone {
    match disposition {
        app::RunDisposition::Reused | app::RunDisposition::Locked => StatusTone::Neutral,
        app::RunDisposition::Blocked => StatusTone::Warning,
        app::RunDisposition::Ready => StatusTone::Info,
        app::RunDisposition::Adopted => StatusTone::Success,
        app::RunDisposition::Failed => StatusTone::Danger,
        app::RunDisposition::Cancelled | app::RunDisposition::ResultUnknown => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn disposition_reason_tone(disposition: app::RunDisposition) -> StatusTone {
    match disposition {
        app::RunDisposition::Failed => StatusTone::Danger,
        app::RunDisposition::Blocked
        | app::RunDisposition::Cancelled
        | app::RunDisposition::ResultUnknown => StatusTone::Warning,
        app::RunDisposition::Reused
        | app::RunDisposition::Locked
        | app::RunDisposition::Ready
        | app::RunDisposition::Adopted => StatusTone::Neutral,
        _ => StatusTone::Neutral,
    }
}

fn retryable_targets(outcomes: &[RunBarOutcome]) -> Vec<app::SymbolId> {
    let mut targets = Vec::new();
    for outcome in outcomes {
        let retryable = match outcome.disposition {
            app::RunDisposition::Failed
            | app::RunDisposition::Blocked
            | app::RunDisposition::ResultUnknown
            | app::RunDisposition::Cancelled => true,
            app::RunDisposition::Adopted
            | app::RunDisposition::Ready
            | app::RunDisposition::Reused
            | app::RunDisposition::Locked => false,
            _ => false,
        };
        if retryable && !targets.contains(&outcome.node) {
            targets.push(outcome.node.clone());
        }
    }
    targets
}

fn error_message(error: &app::AppError) -> SharedString {
    if error.code().as_str().starts_with("project_model.") {
        SharedString::from(format_diagnostic_error(error))
    } else {
        SharedString::from(crate::i18n::localize_error(error).message)
    }
}

pub(crate) fn outcome_reason(
    disposition: app::RunDisposition,
    diagnostics: &[app::Diagnostic],
) -> Option<SharedString> {
    if !diagnostics.is_empty() {
        let messages = diagnostics
            .iter()
            .map(format_diagnostic)
            .collect::<Vec<_>>()
            .join(" · ");
        return Some(SharedString::from(messages));
    }
    match disposition {
        app::RunDisposition::Blocked => Some(
            t!("node.run_bar.outcome.blocked_reason")
                .into_owned()
                .into(),
        ),
        app::RunDisposition::Reused
        | app::RunDisposition::Locked
        | app::RunDisposition::Ready
        | app::RunDisposition::Adopted
        | app::RunDisposition::Failed
        | app::RunDisposition::Cancelled
        | app::RunDisposition::ResultUnknown => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        OutcomeSummary, RunBarEntry, RunBarOutcome, RunBarPlan, RunBarReason, error_message,
        outcome_reason, retryable_targets, scheduled_after_layer, scheduled_for_run,
    };
    use crate::design::StatusTone;
    use app::{NodeKey, RunDisposition, SymbolId};
    use gpui_kit::SharedString;
    use project_model::{Diagnostic, DiagnosticCode, Severity};

    fn outcome(node: &str, disposition: RunDisposition) -> RunBarOutcome {
        RunBarOutcome {
            node: SymbolId::parse(node).expect("symbol"),
            name: SharedString::from(node.to_owned()),
            disposition,
            candidates: 0,
            adopted: false,
            reason: None,
        }
    }

    #[test]
    fn runnable_count_counts_only_scheduled_entries() {
        let entry = |name: &str, reason: RunBarReason| RunBarEntry {
            node: SymbolId::parse(name).expect("symbol"),
            name: SharedString::from(name.to_owned()),
            reason,
            price: None,
            price_amount: None,
            waiting_for_upstream: false,
            detail: None,
            diagnostics: 0,
        };
        let plan = RunBarPlan {
            layers: vec![vec![
                entry(
                    "ready",
                    RunBarReason::Scheduled { prerequisite: false },
                ),
                entry("blocked", RunBarReason::Blocked),
                entry("waiting", RunBarReason::WaitingUpstream),
            ]],
            skipped: Vec::new(),
            quoted: 0,
            unknown: 0,
            unavailable: 0,
        };
        assert_eq!(plan.scheduled_count(), 3);
        assert_eq!(plan.runnable_count(), 1);
    }

    #[test]
    fn scheduled_nodes_are_found_across_quote_layers() {
        let first = SymbolId::parse("first").expect("first symbol");
        let second = SymbolId::parse("second").expect("second symbol");
        let unrelated = SymbolId::parse("unrelated").expect("unrelated symbol");
        let layers = vec![
            vec![NodeKey::global(first.clone())],
            vec![NodeKey::global(second.clone())],
        ];
        assert!(scheduled_for_run(&layers, &first));
        assert!(scheduled_for_run(&layers, &second));
        assert!(!scheduled_for_run(&layers, &unrelated));
        assert!(!scheduled_for_run(&[], &first));
    }

    #[test]
    fn continuing_a_gate_registers_only_the_remaining_layers() {
        let first = SymbolId::parse("first").expect("first symbol");
        let second = SymbolId::parse("second").expect("second symbol");
        let third = SymbolId::parse("third").expect("third symbol");
        let layers = vec![
            vec![NodeKey::global(first.clone())],
            vec![
                NodeKey::global(second.clone()),
                NodeKey::global(third.clone()),
            ],
        ];
        assert_eq!(scheduled_after_layer(&layers, 0), vec![second, third]);
        assert!(scheduled_after_layer(&layers, 1).is_empty());
        assert!(scheduled_after_layer(&layers, usize::MAX).is_empty());
    }

    #[test]
    fn outcome_summary_counts_dispositions() {
        let summary = OutcomeSummary::from_outcomes(&[
            outcome("adopted", RunDisposition::Adopted),
            outcome("ready", RunDisposition::Ready),
            outcome("reused", RunDisposition::Reused),
            outcome("locked", RunDisposition::Locked),
            outcome("failed", RunDisposition::Failed),
            outcome("unknown", RunDisposition::ResultUnknown),
            outcome("blocked", RunDisposition::Blocked),
            outcome("cancelled", RunDisposition::Cancelled),
        ]);
        assert_eq!(
            summary,
            OutcomeSummary {
                succeeded: 4,
                failed: 2,
                blocked: 1,
                cancelled: 1,
            }
        );
    }

    #[test]
    fn all_succeeded_summary_is_success() {
        let summary = OutcomeSummary {
            succeeded: 3,
            ..OutcomeSummary::default()
        };
        assert_eq!(
            summary.status(),
            (StatusTone::Success, "node.run_bar.phase.finished")
        );
    }

    #[test]
    fn all_failed_summary_is_danger() {
        let summary = OutcomeSummary {
            failed: 2,
            ..OutcomeSummary::default()
        };
        assert_eq!(
            summary.status(),
            (StatusTone::Danger, "node.run_bar.phase.failed")
        );
    }

    #[test]
    fn mixed_summary_is_warning() {
        let summary = OutcomeSummary {
            succeeded: 2,
            failed: 1,
            ..OutcomeSummary::default()
        };
        assert_eq!(
            summary.status(),
            (StatusTone::Warning, "node.run_bar.phase.partial")
        );
    }

    #[test]
    fn blocked_summary_is_warning() {
        let summary = OutcomeSummary {
            blocked: 2,
            ..OutcomeSummary::default()
        };
        assert_eq!(
            summary.status(),
            (StatusTone::Warning, "node.run_bar.phase.blocked")
        );
    }

    #[test]
    fn cancelled_summary_is_neutral() {
        let summary = OutcomeSummary {
            cancelled: 2,
            ..OutcomeSummary::default()
        };
        assert_eq!(
            summary.status(),
            (StatusTone::Neutral, "node.run_bar.phase.cancelled")
        );
    }

    #[test]
    fn retryable_targets_keep_order_and_skip_successful_nodes() {
        let targets = retryable_targets(&[
            outcome("ready", RunDisposition::Ready),
            outcome("failed", RunDisposition::Failed),
            outcome("adopted", RunDisposition::Adopted),
            outcome("blocked", RunDisposition::Blocked),
            outcome("reused", RunDisposition::Reused),
            outcome("unknown", RunDisposition::ResultUnknown),
            outcome("cancelled", RunDisposition::Cancelled),
            outcome("locked", RunDisposition::Locked),
            outcome("failed", RunDisposition::Failed),
        ]);
        let addresses = targets.iter().map(|node| node.as_str()).collect::<Vec<_>>();
        assert_eq!(addresses, vec!["failed", "blocked", "unknown", "cancelled"]);
    }

    #[test]
    fn failed_outcome_reason_uses_the_localized_diagnostic() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_PARAMETER,
            Severity::Error,
            0..1,
            String::new(),
        )
        .with_field("prompt");
        let reason = outcome_reason(RunDisposition::Failed, &[diagnostic]).expect("reason");
        assert_eq!(reason.as_ref(), "Parameter \"prompt\" is invalid");
        assert!(!reason.contains("%{"));
    }

    #[test]
    fn outcome_reason_never_leaks_missing_parameter_placeholders() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_VALUE,
            Severity::Error,
            0..1,
            String::new(),
        )
        .with_field("resolution")
        .with_expected("720p");
        let reason = outcome_reason(RunDisposition::Failed, &[diagnostic]).expect("reason");
        assert_eq!(
            reason.as_ref(),
            "Invalid value for \"resolution\"; expected 720p"
        );
        assert!(!reason.contains("%{"));
        let incomplete = Diagnostic::new(
            DiagnosticCode::REQUIRED_FIELD,
            Severity::Error,
            0..1,
            String::new(),
        );
        let reason = outcome_reason(RunDisposition::Failed, &[incomplete]).expect("reason");
        assert_eq!(reason.as_ref(), "A required manifest field is missing");
        assert!(!reason.contains("%{"));
    }

    #[test]
    fn multiple_diagnostics_are_joined_in_the_reason() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let reason = outcome_reason(
            RunDisposition::Failed,
            &[
                Diagnostic::new(
                    DiagnosticCode::INVALID_XML,
                    Severity::Error,
                    0..1,
                    String::new(),
                ),
                Diagnostic::new(
                    DiagnosticCode::REQUIRED_FIELD,
                    Severity::Error,
                    0..1,
                    String::new(),
                ),
            ],
        )
        .expect("reason");
        assert!(reason.as_ref().contains("The XML source is invalid"));
        assert!(reason.as_ref().contains(" · "));
        assert!(!reason.contains("%{"));
    }

    #[test]
    fn project_model_errors_use_format_diagnostic_error() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let error = app::AppError::builder(app::ErrorCode::from_static(
            "project_model.invalid_parameter",
        ))
        .param("field", "aspect_ratio")
        .build();
        let message = error_message(&error);
        assert!(message.contains("aspect_ratio"));
        assert!(!message.contains("%{"));
    }

    #[test]
    fn blocked_outcome_without_diagnostics_has_a_reason() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let reason = outcome_reason(RunDisposition::Blocked, &[]).expect("reason");
        assert_eq!(reason.as_ref(), "Blocked by an upstream node");
        assert!(outcome_reason(RunDisposition::Adopted, &[]).is_none());
    }
}
