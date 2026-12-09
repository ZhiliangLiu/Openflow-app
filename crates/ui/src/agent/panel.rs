use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::agent::cards;
use crate::agent::composer::{Composer, ComposerEvent, ComposerModel};
use crate::agent::transcript::{TranscriptModel, TranscriptRow};
use crate::design::{clickable, icon_button, menu_item, typography};
use crate::perf::WorkloadCounters;
use crate::shell::root::control_size;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const STREAM_FADE: Duration = Duration::from_millis(280);
const STREAM_FADE_STAGGER: Duration = Duration::from_millis(10);

pub struct AgentPanel {
    app_state: Entity<AppState>,
    transcript: Entity<TranscriptModel>,
    composer: Entity<Composer>,
    approvals: Vec<app::PendingApproval>,
    default_selection: Option<app::ModelSelection>,
    session: Option<app::SessionHandle>,
    run: Option<app::TaskHandle<app::AgentOutput>>,
    generation: u64,
    error: Option<app::AppError>,
    _subscriptions: Vec<Subscription>,
}

impl AgentPanel {
    pub fn new(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        counters: std::sync::Arc<WorkloadCounters>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let transcript = cx.new(|cx| TranscriptModel::new(counters, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        let approvals = app_state.read(cx).approvals().to_vec();
        let mut panel = Self {
            app_state: app_state.clone(),
            transcript,
            composer: composer.clone(),
            approvals,
            default_selection: None,
            session: None,
            run: None,
            generation: 0,
            error: None,
            _subscriptions: Vec::new(),
        };
        let state_subscription =
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced => {
                        this.open_session(cx);
                    }
                    AppStateEvent::PendingInteractionsUpdated => {
                        this.approvals = this.app_state.read(cx).approvals().to_vec();
                        cx.notify();
                    }
                    AppStateEvent::SettingsChanged => this.load_models(cx),
                    AppStateEvent::ProjectsListChanged
                    | AppStateEvent::CanvasChanged { .. }
                    | AppStateEvent::CanvasSaveStateChanged { .. }
                    | AppStateEvent::DocumentChanged
                    | AppStateEvent::NodeRunBatchUpdated { .. }
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::LocalModelsChanged
                    | AppStateEvent::UpdateChanged => {}
                },
            );
        panel._subscriptions.push(state_subscription);
        let composer_subscription = cx.subscribe(
            &composer,
            |this, _, event: &ComposerEvent, cx| match event {
                ComposerEvent::Send { text, selection } => {
                    this.send(text.to_string(), selection.clone(), cx);
                }
                ComposerEvent::Stop => this.stop(cx),
            },
        );
        panel._subscriptions.push(composer_subscription);
        panel.open_session(cx);
        panel.load_models(cx);
        panel
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let choices = handle.text_model_choices().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match choices {
                    Ok(choices) => {
                        panel.default_selection =
                            choices.first().map(|choice| choice.selection().clone());
                        let models = choices
                            .into_iter()
                            .map(|choice| {
                                ComposerModel::new(
                                    choice.label().to_owned(),
                                    choice.selection().clone(),
                                    choice.thinking_levels().to_vec(),
                                )
                            })
                            .collect::<Vec<_>>();
                        panel
                            .composer
                            .update(cx, |composer, cx| composer.set_models(models, cx));
                    }
                    Err(error) => ErrorCenter::report("agent.models", error, cx),
                });
            }
        })
        .detach();
    }

    fn open_session(&mut self, cx: &mut Context<Self>) {
        self.open_session_file(None, cx);
    }

    fn open_new_session(&mut self, cx: &mut Context<Self>) {
        self.open_session_file(Some(app::SessionFile::new()), cx);
    }

    fn open_session_file(&mut self, file: Option<app::SessionFile>, cx: &mut Context<Self>) {
        if self.app_state.read(cx).project().is_none() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.generation = self.generation.saturating_add(1);
        self.run = None;
        let generation = self.generation;
        let transcript = self.transcript.clone();
        cx.spawn(async move |this, cx| {
            let session = match handle.open_agent_session(file).await {
                Ok(session) => session,
                Err(error) => {
                    if let Err(update_error) = this.update(cx, |panel, cx| {
                        panel.error = Some(error);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update_error, "agent panel released");
                    }
                    return;
                }
            };
            let (snapshot, mut events) = match handle.subscribe_agent_session(&session).await {
                Ok(value) => value,
                Err(error) => {
                    if let Err(update_error) = this.update(cx, |panel, cx| {
                        panel.error = Some(error);
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update_error, "agent panel released");
                    }
                    return;
                }
            };
            let accepted = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return None;
                }
                panel.session = Some(session.clone());
                let running = snapshot.running;
                let context_usage = snapshot.context_usage.clone();
                panel.composer.update(cx, |composer, cx| {
                    composer.set_running(running, cx);
                    composer.set_context_usage(context_usage, cx);
                });
                let load = transcript.update(cx, |model, cx| model.load_snapshot(snapshot, cx));
                cx.notify();
                Some(load)
            });
            match accepted {
                Ok(Some(load)) => load.await,
                Ok(None) => return,
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before transcript load");
                    return;
                }
            }
            while let Some(delivery) = events.next().await {
                match delivery {
                    app::SessionDelivery::Event { event, .. } => {
                        let outcome = match &event {
                            app::AgentEvent::Done { outcome, .. } => Some(outcome.clone()),
                            _ => None,
                        };
                        let context_usage = match &event {
                            app::AgentEvent::Stats { context, .. } => Some(context.clone()),
                            _ => None,
                        };
                        let current = this.update(cx, |panel, cx| {
                            if panel.generation != generation {
                                return false;
                            }
                            panel.transcript.update(cx, |model, cx| {
                                model.push_stream_event(event, cx);
                            });
                            if let Some(usage) = context_usage {
                                panel.composer.update(cx, |composer, cx| {
                                    composer.set_context_usage(usage, cx);
                                });
                            }
                            if let Some(outcome) = outcome {
                                panel.finish_run(outcome, cx);
                            }
                            true
                        });
                        match current {
                            Ok(true) => {}
                            Ok(false) => break,
                            Err(error) => {
                                logging::warn!(
                                    reason = ?error,
                                    "agent panel released before event"
                                );
                                return;
                            }
                        }
                    }
                    app::SessionDelivery::ResyncRequired => {
                        if let Err(error) = this.update(cx, |panel, cx| panel.open_session(cx)) {
                            logging::warn!(reason = ?error, "agent panel released before resync");
                        }
                        break;
                    }
                    _ => {}
                }
            }
        })
        .detach();
    }

    fn finish_run(&mut self, outcome: app::RunOutcome, cx: &mut Context<Self>) {
        self.run = None;
        self.composer
            .update(cx, |composer, cx| composer.set_running(false, cx));
        if let app::RunOutcome::Failed(error) = outcome {
            self.error = Some(error.into());
        }
        cx.notify();
    }

    pub fn open_history_sheet(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    pub fn insert_skill_command(
        &mut self,
        skill_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = skill_command_text(skill_name);
        self.composer.update(cx, |composer, cx| {
            composer.insert_text(&text, window, cx);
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

    fn send(
        &mut self,
        text: String,
        selection: Option<app::ModelSelection>,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            self.open_session(cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let selection = selection.or_else(|| self.default_selection.clone());
        self.composer
            .update(cx, |composer, cx| composer.set_running(true, cx));
        cx.spawn(async move |this, cx| {
            let request = app::AgentMessage::new(
                session,
                app::UserMessage::new(text),
                app::RunOptions {
                    delivery: None,
                    selection,
                },
            );
            match handle.send_agent_message(request).await {
                Ok(run) => {
                    if let Err(error) = this.update(cx, |panel, _cx| {
                        panel.run = Some(run);
                    }) {
                        logging::warn!(reason = ?error, "agent panel released after send");
                    }
                }
                Err(error) => {
                    if let Err(update_error) = this.update(cx, |panel, cx| {
                        panel.error = Some(error);
                        panel
                            .composer
                            .update(cx, |composer, cx| composer.set_running(false, cx));
                        cx.notify();
                    }) {
                        logging::warn!(reason = ?update_error, "agent panel released after send");
                    }
                }
            }
        })
        .detach();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.run.take() {
            run.cancel();
        }
        self.composer
            .update(cx, |composer, cx| composer.set_running(false, cx));
        cx.notify();
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .transcript
            .read(cx)
            .session_name()
            .cloned()
            .unwrap_or_else(|| SharedString::from(t!("agent.title")));
        let panel = cx.weak_entity();
        let new_chat_label = SharedString::from(t!("agent.new_chat"));
        let theme = cx.global::<AppTheme>();
        h_flex()
            .min_h(rems(2.75))
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(
                typography(div(), TypographyRole::PanelTitle, control_size(cx), cx)
                    .min_w_0()
                    .truncate()
                    .child(name),
            )
            .child(
                icon_button(
                    "agent-session-menu",
                    IconName::Ellipsis,
                    t!("agent.transcript.menu"),
                    true,
                    cx,
                )
                .flex_shrink_0()
                .dropdown_menu(move |menu, _window, cx| {
                    let panel = panel.clone();
                    menu.item(
                        menu_item(new_chat_label.clone(), true, cx)
                            .icon(IconName::Plus)
                            .on_click(move |_, _, cx| {
                                if let Err(error) =
                                    panel.update(cx, |panel, cx| panel.open_new_session(cx))
                                {
                                    logging::warn!(
                                        reason = ?error,
                                        "agent panel released before new session"
                                    );
                                }
                            }),
                    )
                }),
            )
    }

    fn render_approvals(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .px(cx.global::<AppTheme>().style.space.panel_padding)
            .pb_2()
            .children(self.approvals.iter().map(|approval| {
                let panel = cx.weak_entity();
                let current = approval.clone();
                cards::render_approval(approval, false, cx, move |decision, _, cx| {
                    if let Err(error) = panel.update(cx, |panel, cx| {
                        panel.answer(current.clone(), decision, cx);
                    }) {
                        logging::warn!(reason = ?error, "agent panel released before decision");
                    }
                })
            }))
    }
}

fn row_element_id(row: &TranscriptRow) -> ElementId {
    match row {
        TranscriptRow::Welcome => ElementId::Name(SharedString::from("agent-welcome")),
        TranscriptRow::UserMessage { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::AssistantChunk {
            entry_id, chunk_ix, ..
        } => ElementId::named_usize(entry_id.clone(), *chunk_ix),
        TranscriptRow::ThinkingCard { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::ToolCall { entry_id, tool, .. } => {
            ElementId::Name(SharedString::from(format!("{entry_id}-tool-{}", tool.id)))
        }
        TranscriptRow::BrowserTurn { turn_id, .. } => {
            ElementId::Name(SharedString::from(format!("agent-browser-{turn_id}")))
        }
        TranscriptRow::CommandCall { entry_id, .. } => {
            ElementId::Name(SharedString::from(format!("{entry_id}-command")))
        }
        TranscriptRow::Approval { id, .. } => {
            ElementId::Name(SharedString::from(format!("agent-approval-{id}")))
        }
        TranscriptRow::Question { id } => {
            ElementId::Name(SharedString::from(format!("agent-question-{id}")))
        }
        TranscriptRow::PlanChecklist { checklist } => ElementId::Name(SharedString::from(format!(
            "agent-plan-{}-{}",
            checklist.items.len(),
            checklist.explanation.as_deref().unwrap_or_default()
        ))),
        TranscriptRow::SubAgent { view } => {
            ElementId::Name(SharedString::from(format!("agent-sub-{}", view.name)))
        }
        TranscriptRow::StatusNotice { code, .. } => {
            ElementId::Name(SharedString::from(format!("agent-status-{code}")))
        }
    }
}

fn render_row(
    row: &TranscriptRow,
    transcript: &Entity<TranscriptModel>,
    cx: &mut App,
) -> AnyElement {
    match row {
        TranscriptRow::Welcome => v_flex()
            .p_4()
            .items_center()
            .child(
                Label::new(t!("agent.welcome"))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .into_any_element(),
        TranscriptRow::UserMessage {
            view,
            steered,
            from_automation,
            ..
        } => v_flex()
            .gap_1()
            .child(cards::render_user_message(view, cx))
            .when(*steered, |card| {
                card.child(
                    Label::new(t!("agent.composer.steer"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .when(*from_automation, |card| {
                card.child(
                    Label::new(t!("agent.automations"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .into_any_element(),
        TranscriptRow::AssistantChunk {
            text_view, sealed, ..
        } => {
            if *sealed {
                TextView::new(text_view).into_any_element()
            } else {
                StreamingTextView::new(text_view)
                    .code_block_highlighter(|_| Vec::new())
                    .motion(
                        TextViewMotion::default()
                            .with_stream_fade(STREAM_FADE)
                            .with_stream_fade_stagger(STREAM_FADE_STAGGER),
                    )
                    .into_any_element()
            }
        }
        TranscriptRow::ThinkingCard {
            entry_id,
            elapsed_seconds,
            streaming,
            expanded,
            tail_preview,
            detail,
            ..
        } => {
            let label = if *streaming {
                t!("agent.thinking.active", seconds = *elapsed_seconds).into_owned()
            } else {
                t!("agent.thinking.done", seconds = *elapsed_seconds).into_owned()
            };
            let toggle_transcript = transcript.clone();
            let toggle_entry = entry_id.clone();
            let theme = cx.global::<AppTheme>();
            let surface = theme.colors.surface.sunken;
            clickable(
                cards::status_card(theme).id(ElementId::Name(SharedString::from(format!(
                    "agent-thinking-toggle-{entry_id}"
                )))),
                true,
            )
            .hover(|style| style.bg(surface.blend(theme.colors.state.hover)))
            .active(|style| style.bg(surface.blend(theme.colors.state.pressed)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(IconName::Brain)
                    .child(
                        Label::new(SharedString::from(label))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .when(*streaming, |card| {
                card.child(
                    Label::new(tail_preview.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .when(*expanded, |card| {
                card.when_some(detail.clone(), |card, detail| {
                    card.child(TextView::new(&detail))
                })
            })
            .on_click(move |_, _, cx| {
                toggle_transcript.update(cx, |model, cx| {
                    model.toggle_thinking(toggle_entry.as_ref(), cx);
                });
            })
            .into_any_element()
        }
        TranscriptRow::ToolCall { tool, expanded, .. } => {
            cards::render_tool_call(tool, *expanded, cx)
        }
        TranscriptRow::BrowserTurn { calls, .. } => h_flex()
            .gap_2()
            .items_center()
            .child(IconName::Globe)
            .child(
                Label::new(t!("agent.browser"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(Label::new(calls.len().to_string()).text_xs())
            .into_any_element(),
        TranscriptRow::CommandCall {
            command,
            cwd,
            unsandboxed,
            tail_lines,
            total_lines,
            ..
        } => cards::render_command_output(command, cwd, *unsandboxed, tail_lines, *total_lines, cx),
        TranscriptRow::Approval { expired, .. } => h_flex()
            .gap_2()
            .items_center()
            .child(IconName::CircleAlert)
            .child(Label::new(t!("agent.approval.patch")).text_xs())
            .when(*expired, |card| {
                card.child(
                    Label::new(t!("agent.approval.expired"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .into_any_element(),
        TranscriptRow::Question { .. } => h_flex()
            .gap_2()
            .items_center()
            .child(IconName::CircleAlert)
            .child(Label::new(t!("agent.question.title")).text_xs())
            .into_any_element(),
        TranscriptRow::PlanChecklist { checklist } => {
            let completed = checklist
                .items
                .iter()
                .filter(|item| item.status == app::ChecklistStatus::Completed)
                .count();
            cards::status_card(cx.global::<AppTheme>())
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(IconName::CircleCheck)
                        .child(
                            Label::new(SharedString::from(format!(
                                "{} {completed}/{}",
                                t!("agent.plan"),
                                checklist.items.len()
                            )))
                            .text_xs(),
                        ),
                )
                .into_any_element()
        }
        TranscriptRow::SubAgent { view } => h_flex()
            .gap_2()
            .items_center()
            .child(IconName::Bot)
            .child(Label::new(SharedString::from(view.name.clone())).text_xs())
            .into_any_element(),
        TranscriptRow::StatusNotice { code, retryable } => {
            let message = crate::i18n::localize_code(code.as_ref(), &serde_json::Map::new());
            h_flex()
                .gap_2()
                .items_center()
                .child(if *retryable {
                    IconName::TriangleAlert
                } else {
                    IconName::CircleAlert
                })
                .child(Label::new(SharedString::from(message)).text_xs())
                .into_any_element()
        }
    }
}

impl Render for AgentPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transcript = self.transcript.clone();
        let unread = self.transcript.read(cx).unread_while_scrolled_up();
        let theme = cx.global::<AppTheme>();
        let surface = theme.colors.surface.panel;
        let padding = theme.style.space.panel_padding;
        let jump_label = if unread > 0 {
            SharedString::from(t!("agent.transcript.new_content", count = unread))
        } else {
            SharedString::from(t!("agent.composer.jump_latest"))
        };
        let rows = MessageScroller::new(
            "agent-transcript",
            self.transcript.read(cx).scroller().clone(),
            move |index, _window, cx| {
                let row = transcript.read(cx).rows().get(index).cloned();
                let Some(row) = row else {
                    return div().into_any_element();
                };
                div()
                    .id(row_element_id(&row))
                    .px(padding)
                    .pt(padding)
                    .min_w_0()
                    .child(render_row(&row, &transcript, cx))
                    .into_any_element()
            },
        )
        .scrollbar(true)
        .jump_button(true)
        .with_jump_button_label(SharedString::from(t!("agent.composer.jump_latest")))
        .with_jump_button_renderer(move |button| clickable(button, true).label(jump_label))
        .with_bottom_fade(surface)
        .flex_1()
        .min_h_0();

        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(surface)
            .rounded(theme.style.radius.panel)
            .border(theme.style.border.panel_outline)
            .border_color(theme.colors.border.subtle)
            .shadow(theme.shadow(Elevation::Panel))
            .child(self.render_header(cx))
            .child(rows)
            .when(!self.approvals.is_empty(), |view| {
                view.child(self.render_approvals(cx))
            })
            .child(self.composer.clone())
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    div().px_3().pb_2().child(
                        Label::new(crate::i18n::localize_error(error).message)
                            .text_xs()
                            .text_color(cx.theme().danger),
                    ),
                )
            })
    }
}

fn skill_command_text(skill_name: &str) -> String {
    format!("/skill:{skill_name} ")
}

#[cfg(test)]
mod tests {
    use super::skill_command_text;

    #[test]
    fn skill_command_ends_with_a_space() {
        assert_eq!(skill_command_text("outline"), "/skill:outline ");
    }
}
