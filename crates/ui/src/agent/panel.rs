use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::agent::composer::Composer;
use crate::agent::transcript::{TranscriptModel, TranscriptRow};
use crate::perf::WorkloadCounters;
use crate::state::{AppState, AppStateEvent, UiPreferences};

pub struct AgentPanel {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    transcript: Entity<TranscriptModel>,
    composer: Entity<Composer>,
    session: Option<app::SessionHandle>,
    generation: u64,
    error: Option<app::AppError>,
    _subscriptions: Vec<Subscription>,
}

impl AgentPanel {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        counters: std::sync::Arc<WorkloadCounters>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let transcript = cx.new(|cx| TranscriptModel::new(counters, prefs.clone(), cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        let mut panel = Self {
            app_state: app_state.clone(),
            prefs,
            transcript,
            composer,
            session: None,
            generation: 0,
            error: None,
            _subscriptions: Vec::new(),
        };
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.open_session(cx);
            }
        });
        panel._subscriptions.push(subscription);
        panel.open_session(cx);
        panel
    }

    fn open_session(&mut self, cx: &mut Context<Self>) {
        if self.app_state.read(cx).project().is_none() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        let transcript = self.transcript.clone();
        cx.spawn(async move |this, cx| {
            let session = match handle.open_agent_session(None).await {
                Ok(session) => session,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            panel.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let (snapshot, mut events) = match handle.subscribe_agent_session(&session).await {
                Ok(value) => value,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            panel.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.session = Some(session.clone());
                    transcript.update(cx, |model, cx| {
                        model.load_snapshot_background(snapshot, cx);
                    });
                    cx.notify();
                });
            }
            while let Some(delivery) = events.next().await {
                match delivery {
                    app::SessionDelivery::Event { event, .. } => {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |panel, cx| {
                                if panel.generation != generation {
                                    return;
                                }
                                transcript.update(cx, |model, cx| {
                                    model.push_stream_event(event, cx);
                                });
                                cx.notify();
                            });
                        }
                    }
                    app::SessionDelivery::ResyncRequired => {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |panel, cx| {
                                panel.open_session(cx);
                            });
                        }
                        break;
                    }
                    _ => {}
                }
            }
        })
        .detach();
    }

    pub fn open_history_sheet(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    pub fn insert_skill_command(
        &mut self,
        skill_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = format!("/skill:{skill_name}");
        self.composer.update(cx, |composer, cx| {
            composer.input().update(cx, |input, cx| {
                input.set_value(text, window, cx);
            });
        });
    }

    pub fn jump_to_approval(&mut self, _approval_id: &app::ApprovalId, _cx: &mut Context<Self>) {}

    fn answer(
        &mut self,
        approval: app::PendingApproval,
        decision: app::ApprovalDecision,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = handle.answer_approval(approval.id().clone(), decision)
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |panel, cx| {
                    panel.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            self.open_session(cx);
            return;
        };
        let text = self.composer.read(cx).input().read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let message = app::UserMessage::new(text);
        cx.spawn(async move |this, cx| {
            let request = app::AgentMessage::new(
                session,
                message,
                app::RunOptions {
                    delivery: None,
                    selection: None,
                },
            );
            if let Err(error) = handle.send_agent_message(request).await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |panel, cx| {
                    panel.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for AgentPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.prefs;
        let rows = self.transcript.read(cx).rows().len();
        let mut body = v_flex().gap_2();
        let rows_snapshot = self
            .transcript
            .read(cx)
            .rows()
            .iter()
            .enumerate()
            .map(|(index, row)| match row {
                TranscriptRow::Welcome => (
                    index,
                    Label::new(t!("agent.welcome")).text_sm().into_any_element(),
                ),
                TranscriptRow::UserMessage { view, .. } => (
                    index,
                    v_flex()
                        .gap_1()
                        .child(Label::new(view.content.clone()).text_sm())
                        .into_any_element(),
                ),
                TranscriptRow::AssistantChunk { text_view, .. } => {
                    (index, TextView::new(text_view).into_any_element())
                }
                TranscriptRow::ThinkingCard {
                    tail_preview,
                    streaming,
                    ..
                } => (
                    index,
                    Label::new(format!(
                        "{} {}",
                        if *streaming {
                            t!("agent.thinking.active", seconds = "…")
                        } else {
                            t!("agent.thinking.done", seconds = "0")
                        },
                        tail_preview
                    ))
                    .text_xs()
                    .into_any_element(),
                ),
                TranscriptRow::ToolCall { tool, .. } => (
                    index,
                    Label::new(tool.name.clone()).text_xs().into_any_element(),
                ),
                TranscriptRow::Approval { .. } => (
                    index,
                    Label::new(t!("agent.approval.patch_title", count = 1))
                        .text_xs()
                        .into_any_element(),
                ),
                TranscriptRow::Question { .. } => (
                    index,
                    Label::new(t!("agent.question.title"))
                        .text_xs()
                        .into_any_element(),
                ),
                TranscriptRow::PlanChecklist { checklist } => (
                    index,
                    Label::new(format!(
                        "{} {}/{}",
                        t!("agent.plan"),
                        checklist
                            .items
                            .iter()
                            .filter(|item| item.status == app::ChecklistStatus::Completed)
                            .count(),
                        checklist.items.len()
                    ))
                    .text_xs()
                    .into_any_element(),
                ),
                TranscriptRow::SubAgent { view } => (
                    index,
                    Label::new(view.name.clone()).text_xs().into_any_element(),
                ),
                TranscriptRow::StatusNotice { code, .. } => (
                    index,
                    Label::new(code.to_string()).text_xs().into_any_element(),
                ),
                TranscriptRow::CommandCall { command, .. } => (
                    index,
                    Label::new(command.clone()).text_xs().into_any_element(),
                ),
                TranscriptRow::BrowserTurn { .. } => (
                    index,
                    Label::new(t!("agent.browser")).text_xs().into_any_element(),
                ),
                TranscriptRow::ThinkingExpandedChunk { text_view, .. } => {
                    (index, TextView::new(text_view).into_any_element())
                }
            })
            .collect::<Vec<_>>();
        for (index, element) in rows_snapshot {
            body = body.child(div().id(("agent-row", index as u64)).child(element));
        }
        v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(Label::new(t!("agent.title")).text_sm())
                    .child(Label::new(format!("{rows} rows")).text_xs()),
            )
            .child(v_flex().flex_1().min_h_0().gap_1().child(body))
            .when(!self.app_state.read(cx).approvals().is_empty(), |view| {
                view.child(v_flex().gap_1().children(
                    self.app_state.read(cx).approvals().iter().map(|approval| {
                        let summary = match approval.request() {
                            app::ApprovalRequest::ProcessLaunch { .. } => {
                                t!("agent.approval.process_launch")
                            }
                            app::ApprovalRequest::NonLoopbackHttp { .. } => {
                                t!("agent.approval.non_loopback")
                            }
                            app::ApprovalRequest::BundleInstall { .. } => {
                                t!("agent.approval.bundle_install")
                            }
                            app::ApprovalRequest::BundleRemoval { .. } => {
                                t!("agent.approval.bundle_removal")
                            }
                            app::ApprovalRequest::RuntimeProbe { .. } => {
                                t!("agent.approval.runtime_probe")
                            }
                            app::ApprovalRequest::AgentCommand { .. } => {
                                t!("agent.approval.command")
                            }
                            app::ApprovalRequest::AgentPatch { .. } => {
                                t!("agent.approval.patch")
                            }
                            app::ApprovalRequest::GenerationCost { .. } => {
                                t!("agent.approval.cost")
                            }
                            _ => t!("agent.approval.generic"),
                        };
                        let approve = approval.clone();
                        let deny = approval.clone();
                        h_flex()
                            .gap_2()
                            .child(Label::new(summary.into_owned()).text_xs())
                            .child(
                                Button::new(format!("agent-approve-{}", approval.id()))
                                    .ghost()
                                    .small()
                                    .label(t!("connectors.approval.approve"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.answer(
                                            approve.clone(),
                                            app::ApprovalDecision::Approve,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new(format!("agent-deny-{}", approval.id()))
                                    .ghost()
                                    .small()
                                    .label(t!("connectors.approval.deny"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.answer(deny.clone(), app::ApprovalDecision::Deny, cx);
                                    })),
                            )
                    }),
                ))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(Input::new(self.composer.read(cx).input()))
                    .child(
                        h_flex().justify_end().gap_1().child(
                            Button::new("agent-send")
                                .primary()
                                .small()
                                .label(t!("agent.composer.send"))
                                .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                        ),
                    ),
            )
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}
