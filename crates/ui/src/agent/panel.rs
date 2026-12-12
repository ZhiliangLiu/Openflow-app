use std::rc::Rc;
use std::time::Duration;

use app::AppHandle;
use app::ContextUsage;
use gpui_kit::assets::IconName;
use gpui_kit::base::text::{TextView as StreamingTextView, TextViewMotion};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::agent::cards;
use crate::agent::composer::{Composer, ComposerEvent, ComposerModel, PendingMention};
use crate::agent::transcript::{TranscriptModel, TranscriptRow};
use crate::assets::{EmptyArtScene, empty_art_path};
use crate::design::brand::BrandBackdrop;
use crate::design::icon_button::markdown_with_code_copy;
use crate::design::icons::{Concept, concept, status};
use crate::design::media::cache::{ThumbnailCache, ThumbnailRequest};
use crate::design::{
    AppMenu, AppMenuItem, Disclosure, InlineAlert, ReferenceAnchor, ReferenceDetails,
    ReferenceDetailsEvent, StageProgress, StatusTone, Surface, SurfaceVariant, action_button,
    apply_reference_edit, diagnostic_message, icon_button, reference_chips, typography,
};
use crate::i18n::localize_error;
use crate::motion::MotionEasing;
use crate::perf::WorkloadCounters;
use crate::shell::root::control_size;
use crate::state::errors::ErrorClass;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const MESSAGE_IMAGE_CACHE_BYTES: usize = 16_777_216;
const RETRY_TICK: Duration = Duration::from_secs(1);

#[derive(Clone)]
struct LastMessage {
    text: String,
    mentions: Vec<PendingMention>,
    selection: Option<app::ModelSelection>,
}

#[derive(Clone, Debug)]
pub struct LocateMention(app::AgentMention);

impl LocateMention {
    pub fn mention(&self) -> &app::AgentMention {
        &self.0
    }
}

impl EventEmitter<LocateMention> for AgentPanel {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocateReference(String);

impl LocateReference {
    pub fn source(&self) -> &str {
        &self.0
    }
}

impl EventEmitter<LocateReference> for AgentPanel {}

struct ChatError {
    error: app::AppError,
    retry_remaining: Option<u64>,
}

pub struct AgentPanel {
    app_state: Entity<AppState>,
    transcript: Entity<TranscriptModel>,
    composer: Entity<Composer>,
    reference_details: Entity<ReferenceDetails>,
    thumbnails: Entity<ThumbnailCache>,
    approvals: Vec<app::PendingApproval>,
    default_selection: Option<app::ModelSelection>,
    session: Option<app::SessionHandle>,
    run: Option<app::TaskHandle<app::AgentOutput>>,
    generation: u64,
    error: Option<ChatError>,
    retry_task: Option<Task<()>>,
    mention_query_task: Option<Task<()>>,
    templates_generation: u64,
    templates_task: Option<Task<()>>,
    templates: Vec<app::TemplateEntry>,
    last_message: Option<LastMessage>,
    pending_prompt: Option<LastMessage>,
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
        let reference_details = cx.new(|cx| ReferenceDetails::new(app_state.clone(), cx));
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, MESSAGE_IMAGE_CACHE_BYTES, cx));
        let approvals = app_state.read(cx).approvals().to_vec();
        let mut panel = Self {
            app_state: app_state.clone(),
            transcript,
            composer: composer.clone(),
            reference_details,
            thumbnails: thumbnails.clone(),
            approvals,
            default_selection: None,
            session: None,
            run: None,
            generation: 0,
            error: None,
            retry_task: None,
            mention_query_task: None,
            templates_generation: 0,
            templates_task: None,
            templates: Vec::new(),
            last_message: None,
            pending_prompt: None,
            _subscriptions: Vec::new(),
        };
        let state_subscription =
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::ProjectChanged => {
                        this.pending_prompt = None;
                        this.last_message = None;
                        this.templates.clear();
                        this.composer.update(cx, |composer, cx| {
                            composer.set_templates(Vec::new(), cx);
                            composer.clear_pending_mentions(cx);
                        });
                        this.open_session(cx);
                        this.load_templates(cx);
                    }
                    AppStateEvent::SnapshotReplaced => {
                        this.open_session(cx);
                        this.load_templates(cx);
                    }
                    AppStateEvent::PendingInteractionsUpdated => {
                        this.approvals = this.app_state.read(cx).approvals().to_vec();
                        cx.notify();
                    }
                    AppStateEvent::SettingsChanged => this.load_models(cx),
                    AppStateEvent::ProjectsListChanged
                    | AppStateEvent::DocumentChanged
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::LocalModelsChanged
                    | AppStateEvent::RepositoryChanged
                    | AppStateEvent::TrashChanged
                    | AppStateEvent::UpdateChanged => {}
                },
            );
        panel._subscriptions.push(state_subscription);
        let composer_subscription = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &ComposerEvent, window, cx| match event {
                ComposerEvent::Send {
                    text,
                    mentions,
                    selection,
                } => {
                    this.send(text.to_string(), mentions.clone(), selection.clone(), cx);
                }
                ComposerEvent::Stop => this.stop(cx),
                ComposerEvent::PreviewTemplate { id } => {
                    let mention = app::AgentMention {
                        id: format!("preview-{id}"),
                        label: format!("template:{id}"),
                        source: app::MentionSource::Template {
                            id: id.clone(),
                            template_kind: String::new(),
                        },
                        data_type: "STRING".to_owned(),
                        value: serde_json::Value::Null,
                    };
                    this.locate_mention(mention, cx);
                }
                ComposerEvent::QueryMentions {
                    request_id,
                    scope,
                    text,
                } => {
                    this.query_mentions(*request_id, scope.clone(), text.clone(), cx);
                }
                ComposerEvent::ReferenceActivated(source) => {
                    this.open_reference_details(source.clone(), window, cx);
                }
                ComposerEvent::ReferenceJumpRequested(source) => {
                    this.jump_from_chip(source.clone(), window, cx);
                }
            },
        );
        panel._subscriptions.push(composer_subscription);
        let details_subscription = cx.subscribe_in(
            &panel.reference_details,
            window,
            |panel, _, event: &ReferenceDetailsEvent, window, cx| match event {
                ReferenceDetailsEvent::Jump { source } => {
                    panel.jump_from_details(source.clone(), window, cx);
                }
                ReferenceDetailsEvent::Edit {
                    source,
                    replacement,
                } => {
                    panel.edit_reference(source.clone(), replacement.clone(), window, cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    source,
                    restore_focus: true,
                } => {
                    panel.restore_reference_focus(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    restore_focus: false,
                    ..
                } => {
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::AnchorLost { source } => {
                    panel.restore_reference_focus_without_reveal(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
            },
        );
        panel._subscriptions.push(details_subscription);
        let thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        panel._subscriptions.push(thumbnails_subscription);
        let activation_subscription = cx.observe_window_activation(window, |_, _, cx| cx.notify());
        panel._subscriptions.push(activation_subscription);
        panel.open_session(cx);
        panel.load_models(cx);
        panel.load_templates(cx);
        panel
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let choices = handle.text_model_choices().await;
            if let Err(error) = this.update(cx, |panel, cx| match choices {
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
            }) {
                logging::warn!(reason = ?error, "agent panel released before model choices");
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
                        panel.report_error(error, cx);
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
                        panel.report_error(error, cx);
                    }) {
                        logging::warn!(reason = ?update_error, "agent panel released");
                    }
                    return;
                }
            };
            let assistant_messages = snapshot
                .messages
                .iter()
                .filter(|message| message.role == app::SessionMessageRole::Assistant)
                .map(|message| message.id.clone())
                .collect::<Vec<_>>();
            let accepted = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return None;
                }
                panel.session = Some(session.clone());
                let running = snapshot.running;
                let context_usage = snapshot.context_usage.clone();
                let semantic = panel.app_state.read(cx).semantic_snapshot().cloned();
                panel.composer.update(cx, |composer, cx| {
                    composer.set_running(running, cx);
                    composer.set_context_usage(context_usage, cx);
                    composer.set_semantic_snapshot(semantic.clone(), cx);
                });
                let load = transcript.update(cx, |model, cx| {
                    model.set_semantic_snapshot(semantic, cx);
                    model.load_snapshot(snapshot, cx)
                });
                cx.notify();
                Some(load)
            });
            match accepted {
                Ok(Some(load)) => {
                    load.await;
                    if let Err(error) = this.update(cx, |panel, cx| {
                        if panel.generation == generation
                            && let Some(pending) = panel.pending_prompt.take()
                        {
                            panel.send(pending.text, pending.mentions, pending.selection, cx);
                        }
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "agent panel released before pending prompt dispatch"
                        );
                    }
                }
                Ok(None) => return,
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before transcript load");
                    return;
                }
            }
            let diagnostics_transcript = transcript.clone();
            let diagnostics_session = session.clone();
            let diagnostics_handle = handle.clone();
            cx.spawn(async move |cx| {
                for message_id in assistant_messages {
                    match diagnostics_handle
                        .agent_reply_diagnostics(&diagnostics_session, &message_id)
                        .await
                    {
                        Ok(diagnostics) if !diagnostics.is_empty() => {
                            let identifier = SharedString::from(message_id);
                            diagnostics_transcript.update(cx, |model, cx| {
                                model.set_reply_diagnostics(identifier, diagnostics, cx)
                            });
                        }
                        Ok(_) => {}
                        Err(error) => {
                            logging::debug!(
                                code = %error.code(),
                                "reply diagnostics unavailable"
                            );
                        }
                    }
                }
            })
            .detach();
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
            self.report_error(error.into(), cx);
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

    pub fn insert_reference_text(
        &mut self,
        reference: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.insert_text(reference, window, cx);
        });
    }

    pub fn submit_external_prompt(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.send(prompt, Vec::new(), None, cx);
    }

    pub(crate) fn snapshot_seed_conversation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transcript.update(cx, |transcript, cx| {
            transcript.snapshot_show_conversation(
                "@{linxiao} 把客栈门口的雨夜镜头写成三格分镜，保持青色布衣和左眉疤。",
                "已按 @{linxiao} 的默认变体整理雨夜推门分镜。\n\n1. 全景：客栈木门在雨幕里半开，灯笼照亮湿漉漉的石阶。\n\n2. 中景：@{linxiao} 停在门槛外，左眉尾的浅疤被侧光勾出。\n\n3. 近景：手指推开木门，雨珠从袖口滑落。\n\n需要我把这三格写成 `nodes/shot.xml` 的 image-gen 节点吗？",
                cx,
            );
        });
        self.insert_reference_text("@{linxiao} ", window, cx);
        self.composer.update(cx, |composer, cx| {
            composer.set_context_usage(
                Some(ContextUsage {
                    tokens: 18_240,
                    context_window: 200_000,
                    percent: 9.12,
                }),
                cx,
            );
            composer.set_running(false, cx);
        });
        cx.notify();
    }

    pub(crate) fn snapshot_conversation_ready(&self, cx: &App) -> bool {
        self.transcript.read(cx).rows().len() > 1
    }

    pub fn refresh_templates(&mut self, cx: &mut Context<Self>) {
        self.load_templates(cx);
    }

    pub fn attach_template(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self
            .templates
            .iter()
            .find(|entry| entry.id() == id)
            .cloned()
        {
            self.composer.update(cx, |composer, cx| {
                composer.attach_template(&entry, window, cx);
            });
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(document) = handle.read_template(&id).await else {
                return;
            };
            let entry = document.entry().clone();
            if let Err(error) = cx.update(|window, cx| {
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.composer.update(cx, |composer, cx| {
                            composer.attach_template(&entry, window, cx);
                        });
                    });
                }
            }) {
                logging::warn!(reason = ?error, "agent panel template attach dropped");
            }
        })
        .detach();
    }

    fn load_templates(&mut self, cx: &mut Context<Self>) {
        self.templates_generation = self.templates_generation.wrapping_add(1);
        let generation = self.templates_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.templates_task = Some(cx.spawn(async move |this, cx| {
            let Ok(templates) = handle.list_templates().await else {
                return;
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.templates_generation != generation {
                    return;
                }
                panel.templates = templates.clone();
                panel
                    .composer
                    .update(cx, |composer, cx| composer.set_templates(templates, cx));
            }) {
                logging::warn!(reason = ?error, "agent panel released before templates loaded");
            }
        }));
    }

    fn query_mentions(
        &mut self,
        request_id: u64,
        scope: app::MentionScope,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        self.mention_query_task = Some(cx.spawn(async move |this, cx| {
            let mut query = app::MentionQuery::new(scope).with_limit(20);
            if !text.trim().is_empty() {
                query = query.with_text(text);
            }
            let items = match handle.mention_candidates(query).await {
                Ok(page) => page.items().to_vec(),
                Err(error) => {
                    logging::warn!(
                        code = error.code().as_str(),
                        "mention candidates query failed"
                    );
                    Vec::new()
                }
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                panel.composer.update(cx, |composer, cx| {
                    composer.apply_remote_mentions(request_id, items, cx);
                });
            }) {
                logging::warn!(reason = ?error, "agent panel released before mention query finished");
            }
        }));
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
                    panel.report_error(error, cx);
                });
            }
        })
        .detach();
    }

    fn report_error(&mut self, error: app::AppError, cx: &mut Context<Self>) {
        self.retry_task = None;
        let retry_remaining = retry_seconds(&error);
        self.error = Some(ChatError {
            error,
            retry_remaining,
        });
        if retry_remaining.is_some() {
            self.retry_task = Some(retry_countdown(cx));
        }
        cx.notify();
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.last_message.clone() else {
            return;
        };
        self.retry_task = None;
        self.error = None;
        self.send(last.text, last.mentions, last.selection, cx);
    }

    fn locate_mention(&mut self, mention: app::AgentMention, cx: &mut Context<Self>) {
        cx.emit(LocateMention(mention));
    }

    fn open_reference_details(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        if editor.read(cx).is_composing() {
            return;
        }
        let Some(anchor) = editor.update(cx, |editor, cx| editor.track_reference(&source, cx))
        else {
            return;
        };
        self.reference_details.update(cx, |details, cx| {
            details.open(source, ReferenceAnchor::tracking(anchor), window, cx);
        });
    }

    fn jump_from_chip(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        if editor.read(cx).is_composing() {
            return;
        }
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference(&source));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            self.jump_from_details(source, window, cx);
            return;
        }
        self.open_reference_details(source, window, cx);
    }

    fn edit_reference(
        &mut self,
        source: String,
        replacement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        match apply_reference_edit(&editor, &source, &replacement, window, cx) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                logging::warn!(reason = ?error, "composer reference edit refused");
                return;
            }
        }
        self.composer
            .update(cx, |composer, cx| composer.refresh_references(cx));
        let anchor = editor.update(cx, |editor, cx| editor.track_reference(&replacement, cx));
        match anchor {
            Some(anchor) => self.reference_details.update(cx, |details, cx| {
                details.retarget(replacement, Some(ReferenceAnchor::tracking(anchor)), cx);
            }),
            None => {
                self.close_reference_details(cx);
                self.restore_reference_focus_without_reveal(replacement, window, cx);
            }
        }
    }

    fn jump_from_details(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_reference_details(cx);
        self.restore_reference_focus(source.clone(), window, cx);
        cx.emit(LocateReference(source));
    }

    fn restore_reference_focus(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.focus_reference(&source, window, cx);
        });
    }

    fn restore_reference_focus_without_reveal(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            if !editor.focus_reference_without_reveal(&source, window, cx) {
                editor.focus(window, cx);
            }
        });
    }

    fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.composer.read(cx).input().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    }

    fn close_reference_details(&mut self, cx: &mut Context<Self>) {
        self.clear_tracked_reference(cx);
        self.reference_details
            .update(cx, |details, cx| details.close(cx));
    }

    fn send(
        &mut self,
        text: String,
        mentions: Vec<PendingMention>,
        selection: Option<app::ModelSelection>,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() && mentions.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            self.pending_prompt = Some(LastMessage {
                text,
                mentions,
                selection,
            });
            self.open_session(cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let selection = selection.or_else(|| self.default_selection.clone());
        self.retry_task = None;
        self.error = None;
        self.last_message = Some(LastMessage {
            text: text.clone(),
            mentions: mentions.clone(),
            selection: selection.clone(),
        });
        self.composer
            .update(cx, |composer, cx| composer.set_running(true, cx));
        cx.spawn(async move |this, cx| {
            let mut resolved = Vec::with_capacity(mentions.len());
            for item in mentions {
                match handle.resolve_mention(item.reference).await {
                    Ok(mention) => resolved.push(mention),
                    Err(error) => {
                        if let Err(update_error) = this.update(cx, |panel, cx| {
                            panel.report_error(error, cx);
                            panel
                                .composer
                                .update(cx, |composer, cx| composer.set_running(false, cx));
                        }) {
                            logging::warn!(
                                reason = ?update_error,
                                "agent panel released after mention resolution error"
                            );
                        }
                        return;
                    }
                }
            }
            let request = app::AgentMessage::new(
                session,
                app::UserMessage::new(text).with_mentions(resolved),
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
                        panel.report_error(error, cx);
                        panel
                            .composer
                            .update(cx, |composer, cx| composer.set_running(false, cx));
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
                    concept(Concept::More),
                    t!("agent.transcript.menu"),
                    true,
                    cx,
                )
                .flex_shrink_0()
                .dropdown_menu(move |menu, window, cx| {
                    let panel = panel.clone();
                    AppMenu::new()
                        .item(AppMenuItem::new(new_chat_label.clone()).on_select(
                            move |_, _, cx| {
                                if let Err(error) = panel.update(cx, |panel, cx| {
                                    panel.open_new_session(cx);
                                }) {
                                    logging::warn!(
                                        reason = ?error,
                                        "agent panel released before new session"
                                    );
                                }
                            },
                        ))
                        .build_in(menu, window, cx)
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

    fn render_error(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chat_error = self.error.as_ref()?;
        let localized = localize_error(&chat_error.error);
        let retry_wait = chat_error
            .retry_remaining
            .filter(|remaining| *remaining > 0);
        let tone = error_tone(&chat_error.error);
        let retry_label = retry_wait.map_or_else(
            || SharedString::from(t!("agent.retry.button").into_owned()),
            |seconds| {
                SharedString::from(t!("agent.retry.countdown", seconds = seconds).into_owned())
            },
        );
        let retry = chat_error.error.retryable().then(|| {
            action_button("agent-error-retry", retry_wait.is_none(), cx)
                .outline()
                .label(retry_label)
                .on_click(cx.listener(|panel, _, _, cx| panel.retry(cx)))
        });
        let mut alert = InlineAlert::new("agent-error", localized.message).tone(tone);
        if let Some(retry) = retry {
            alert = alert.action(retry);
        }
        if let Some(quote) = localized.external_quote {
            alert = alert.detail(quote);
        }
        Some(div().px_3().pb_2().child(alert).into_any_element())
    }
}

fn retry_seconds(error: &app::AppError) -> Option<u64> {
    match error.params().get("retry_after_seconds") {
        Some(app::ParamValue::Integer(seconds)) if *seconds > 0 => {
            Some(u64::try_from(*seconds).unwrap_or(u64::MAX))
        }
        _ => None,
    }
}

fn retry_countdown(cx: &mut Context<AgentPanel>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(RETRY_TICK).await;
            let keep_going = match this.update(cx, |panel, cx| {
                let Some(remaining) = panel
                    .error
                    .as_mut()
                    .and_then(|error| error.retry_remaining.as_mut())
                else {
                    return false;
                };
                let keep_going = tick_retry_remaining(remaining);
                cx.notify();
                keep_going
            }) {
                Ok(keep_going) => keep_going,
                Err(error) => {
                    logging::warn!(reason = ?error, "agent panel released before retry tick");
                    return;
                }
            };
            if !keep_going {
                return;
            }
        }
    })
}

fn tick_retry_remaining(remaining: &mut u64) -> bool {
    *remaining = remaining.saturating_sub(1);
    *remaining > 0
}

fn error_tone(error: &app::AppError) -> StatusTone {
    match ErrorClass::classify("agent.panel", error) {
        ErrorClass::Offline | ErrorClass::RateLimit => StatusTone::Warning,
        ErrorClass::ProviderAuth
        | ErrorClass::Server
        | ErrorClass::FilePermission
        | ErrorClass::MissingFile
        | ErrorClass::DiskSpace
        | ErrorClass::ExternalModification
        | ErrorClass::Program => StatusTone::Danger,
    }
}

fn row_element_id(row: &TranscriptRow) -> ElementId {
    match row {
        TranscriptRow::Welcome => ElementId::Name(SharedString::from("agent-welcome")),
        TranscriptRow::UserMessage { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::AssistantChunk {
            entry_id, chunk_ix, ..
        } => ElementId::named_usize(entry_id.clone(), *chunk_ix),
        TranscriptRow::AssistantReferences { message_id, .. } => {
            ElementId::Name(SharedString::from(format!("{message_id}-references")))
        }
        TranscriptRow::ThinkingCard { entry_id, .. } => ElementId::Name(entry_id.clone()),
        TranscriptRow::ToolCall { entry_id, tool } => {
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

fn surface_inset(cx: &App) -> Surface {
    let theme = cx.global::<AppTheme>();
    Surface::new()
        .variant(SurfaceVariant::Inset)
        .padding(theme.style.space.panel_padding)
        .gap(theme.style.space.control_gap)
}

fn render_empty_conversation(composer: &Entity<Composer>, animate: bool, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let motion_tokens = theme.style.motion;
    let enter_easing = crate::motion::easing(MotionEasing::Enter, cx);
    let banner_path = empty_art_path(EmptyArtScene::Agent, theme.mode);
    let title = SharedString::from(t!("agent.welcome").into_owned());
    let description = SharedString::from(t!("agent.empty.description").into_owned());
    let suggestions = [
        ("agent.empty.suggestion.script", Concept::Generate),
        ("agent.empty.suggestion.scene", Concept::Scene),
        ("agent.empty.suggestion.review", Concept::Document),
    ];
    let banner = div()
        .w_full()
        .h(px(124.))
        .rounded(theme.style.radius.card)
        .border_1()
        .border_color(theme.colors.border.subtle)
        .overflow_hidden()
        .child(img(banner_path).object_fit(ObjectFit::Cover).size_full());
    let body = v_flex()
        .w_full()
        .min_w_0()
        .p(theme.style.space.panel_padding)
        .gap_3()
        .child(banner)
        .child(typography(div(), TypographyRole::SectionTitle, size, cx).child(title))
        .child(
            typography(div(), TypographyRole::Body, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(description),
        )
        .children(
            suggestions
                .into_iter()
                .enumerate()
                .map(|(index, (key, icon))| {
                    let prompt = t!(key).into_owned();
                    let composer = composer.clone();
                    let label = SharedString::from(prompt.clone());
                    let card = Surface::new()
                        .variant(SurfaceVariant::Card)
                        .padding(theme.style.space.control_gap)
                        .interactive(ElementId::Name(format!("agent-suggestion-{key}").into()))
                        .gap_2()
                        .on_click(move |_, window, cx| {
                            composer.update(cx, |composer, cx| {
                                composer.insert_text(&prompt, window, cx);
                            });
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Icon::new(concept(icon))
                                        .xsmall()
                                        .text_color(theme.colors.text.secondary),
                                )
                                .child(
                                    typography(div().min_w_0(), TypographyRole::Control, size, cx)
                                        .child(label),
                                ),
                        );
                    if !animate {
                        return card.into_any_element();
                    }
                    let delay = crate::motion::stagger_delay(index, cx);
                    let total = motion_tokens.normal + delay;
                    let total_secs = total.as_secs_f32().max(0.001);
                    let delay_secs = delay.as_secs_f32();
                    let normal_secs = motion_tokens.normal.as_secs_f32().max(0.001);
                    let distance = motion_tokens.distance_short;
                    let enter_easing = enter_easing.clone();
                    div()
                        .w_full()
                        .child(card)
                        .with_animation(
                            ElementId::Name(format!("agent-suggestion-reveal-{key}").into()),
                            Animation::new(total).with_easing(move |progress| {
                                let local = ((progress * total_secs - delay_secs) / normal_secs)
                                    .clamp(0.0, 1.0);
                                enter_easing.sample(local)
                            }),
                            move |element, delta| {
                                let delta = delta.clamp(0.0, 1.0);
                                element
                                    .relative()
                                    .top(distance * (1.0 - delta))
                                    .opacity(delta)
                            },
                        )
                        .into_any_element()
                }),
        );
    BrandBackdrop::new().child(body).into_any_element()
}

fn thinking_pulse(entry_id: &SharedString, cx: &App, window: &Window) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let color = theme.colors.text.muted;
    let ambient = crate::motion::allows_ambient(cx) && window.is_window_active();
    let duration = theme.style.motion.normal * 4;
    h_flex()
        .items_center()
        .gap(px(2.))
        .children((0..3).map(|index| {
            let dot = div()
                .size(px(3.))
                .rounded(theme.style.radius.full)
                .bg(color);
            if !ambient {
                return dot.opacity(0.4).into_any_element();
            }
            let offset = index as f32 / 3.;
            dot.with_animation(
                ElementId::Name(format!("agent-thinking-dot-{entry_id}-{index}").into()),
                Animation::new(duration).repeat(),
                move |dot, progress| {
                    let phase = (progress + offset).fract();
                    let lift = (phase * std::f32::consts::PI).sin();
                    dot.opacity(0.35 + 0.65 * lift)
                },
            )
            .into_any_element()
        }))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The thinking card threads the row's mutable view state and the panel's shared services through one render."
)]
fn render_thinking_card(
    entry_id: &SharedString,
    elapsed_seconds: u32,
    streaming: bool,
    expanded: bool,
    detail: Option<&Entity<gpui_kit::base::text::TextViewState>>,
    transcript: &Entity<TranscriptModel>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let label = if streaming {
        t!("agent.thinking.active", seconds = elapsed_seconds).into_owned()
    } else {
        t!("agent.thinking.done", seconds = elapsed_seconds).into_owned()
    };
    let leading = if streaming {
        thinking_pulse(entry_id, cx, window)
    } else {
        Icon::new(concept(Concept::Thinking))
            .xsmall()
            .text_color(theme.colors.text.muted)
            .into_any_element()
    };
    let summary = h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(leading)
        .child(
            typography(div(), TypographyRole::Metadata, size, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(label)),
        );
    let toggle_transcript = transcript.downgrade();
    let toggle_entry = entry_id.clone();
    surface_inset(cx)
        .padding(theme.style.space.control_gap)
        .child(
            Disclosure::new(ElementId::Name(
                format!("agent-thinking-{entry_id}").into(),
            ))
            .with_size(Size::Small)
            .expanded(expanded)
            .on_change(move |_, _, cx| {
                if let Err(error) = toggle_transcript.update(cx, |model, cx| {
                    model.toggle_thinking(toggle_entry.as_ref(), cx);
                }) {
                    logging::warn!(reason = ?error, "transcript released before thinking toggle");
                }
            })
            .summary(summary)
            .when_some(detail.cloned(), |disclosure, detail| {
                disclosure.child(markdown_with_code_copy(&detail, cx))
            }),
        )
        .into_any_element()
}

fn plan_progress(checklist: &app::Checklist, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let key = checklist
        .items
        .iter()
        .map(|item| item.step.as_str())
        .collect::<Vec<_>>()
        .join("|");
    let stages = checklist
        .items
        .iter()
        .map(|item| SharedString::from(item.step.clone()))
        .collect::<Vec<_>>();
    let current = checklist
        .items
        .iter()
        .position(|item| item.status != app::ChecklistStatus::Completed)
        .unwrap_or(checklist.items.len());
    let mut card = surface_inset(cx).child(
        typography(div(), TypographyRole::Caption, size, cx)
            .text_color(theme.colors.text.secondary)
            .child(t!("agent.plan").into_owned()),
    );
    if !stages.is_empty() {
        card = card.child(
            StageProgress::new(ElementId::Name(format!("agent-plan-progress-{key}").into()))
                .stages(stages)
                .current(current, None),
        );
    }
    if let Some(explanation) = checklist.explanation.as_ref() {
        card = card.child(
            typography(div(), TypographyRole::Body, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(SharedString::from(explanation.clone())),
        );
    }
    card.into_any_element()
}

#[derive(Clone, Copy)]
struct RowRenderContext<'a> {
    transcript: &'a Entity<TranscriptModel>,
    composer: &'a Entity<Composer>,
    thumbnails: &'a Entity<ThumbnailCache>,
    panel: &'a WeakEntity<AgentPanel>,
    app: &'a AppHandle,
    window: &'a Window,
    suggestions_animate: bool,
}

fn render_row(row: &TranscriptRow, context: &RowRenderContext<'_>, cx: &App) -> AnyElement {
    let RowRenderContext {
        transcript,
        composer,
        thumbnails,
        panel,
        app,
        window,
        suggestions_animate,
    } = *context;
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let secondary = theme.colors.text.secondary;
    let muted = theme.colors.text.muted;
    let warning = theme.colors.status.warning;
    let danger = theme.colors.status.danger;
    let stream_fade = theme.style.motion.normal;
    let stream_stagger = theme.style.motion.stagger_step;
    match row {
        TranscriptRow::Welcome => render_empty_conversation(composer, suggestions_animate, cx),
        TranscriptRow::UserMessage {
            view,
            steered,
            from_automation,
            ..
        } => v_flex()
            .gap_1()
            .child({
                let panel = (*panel).clone();
                let on_mention = Rc::new(
                    move |mention: app::AgentMention, _: &mut Window, cx: &mut App| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| panel.locate_mention(mention, cx));
                        }
                    },
                );
                cards::render_user_message(
                    view,
                    thumbnails,
                    app,
                    Some(on_mention),
                    window.scale_factor(),
                    cx,
                )
            })
            .when(*steered, |card| {
                card.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(muted)
                        .child(t!("agent.composer.steer").into_owned()),
                )
            })
            .when(*from_automation, |card| {
                card.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(muted)
                        .child(t!("agent.automations").into_owned()),
                )
            })
            .into_any_element(),
        TranscriptRow::AssistantChunk {
            entry_id,
            chunk_ix,
            text_view,
            source,
            sealed,
        } => {
            let body = if *sealed {
                markdown_with_code_copy(text_view, cx).into_any_element()
            } else {
                StreamingTextView::new(text_view)
                    .code_block_highlighter(|_| Vec::new())
                    .motion(
                        TextViewMotion::default()
                            .with_stream_fade(stream_fade)
                            .with_stream_fade_stagger(stream_stagger),
                    )
                    .into_any_element()
            };
            v_flex()
                .min_w_0()
                .gap_1()
                .child(body)
                .when(*sealed, |column| {
                    column.child(h_flex().justify_end().child(cards::copy_action(
                        ElementId::named_usize(entry_id.clone(), *chunk_ix),
                        source.clone(),
                    )))
                })
                .into_any_element()
        }
        TranscriptRow::AssistantReferences {
            message_id,
            references,
        } => {
            let model = transcript.read(cx);
            let snapshot = model.semantic_snapshot().map(|snapshot| snapshot.core());
            let diagnostics = model.reply_diagnostics(message_id);
            let chips = reference_chips(
                &format!("agent-reference-{message_id}"),
                references,
                snapshot,
                None,
            );
            let alerts = diagnostics.iter().enumerate().map(|(index, diagnostic)| {
                let tone = match diagnostic.severity() {
                    Some("error") => StatusTone::Danger,
                    Some("warning") => StatusTone::Warning,
                    Some(_) => StatusTone::Info,
                    None => StatusTone::Info,
                };
                InlineAlert::new(
                    ElementId::Name(format!("agent-diagnostic-{message_id}-{index}").into()),
                    diagnostic_message(diagnostic.code()),
                )
                .tone(tone)
                .detail(SharedString::from(diagnostic.message().to_owned()))
            });
            v_flex()
                .min_w_0()
                .gap_1()
                .when_some(chips, |column, chips| {
                    column
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(muted)
                                .child(t!("agent.transcript.references").into_owned()),
                        )
                        .child(chips)
                })
                .children(alerts)
                .into_any_element()
        }
        TranscriptRow::ThinkingCard {
            entry_id,
            elapsed_seconds,
            streaming,
            expanded,
            detail,
            ..
        } => render_thinking_card(
            entry_id,
            *elapsed_seconds,
            *streaming,
            *expanded,
            detail.as_ref(),
            transcript,
            window,
            cx,
        ),
        TranscriptRow::ToolCall { tool, .. } => {
            let expanded = transcript.read(cx).tool_expanded(&tool.id);
            let weak = transcript.downgrade();
            cards::render_tool_call(tool, expanded, &weak, cx)
        }
        TranscriptRow::BrowserTurn { calls, .. } => h_flex()
            .gap_2()
            .items_center()
            .child(
                Icon::new(concept(Concept::Assistant))
                    .xsmall()
                    .text_color(secondary),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(secondary)
                    .child(t!("agent.browser").into_owned()),
            )
            .child(
                typography(div(), TypographyRole::Metadata, size, cx)
                    .child(SharedString::from(calls.len().to_string())),
            )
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
            .child(
                Icon::new(status(StatusTone::Warning))
                    .xsmall()
                    .text_color(warning),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .child(t!("agent.approval.patch").into_owned()),
            )
            .when(*expired, |card| {
                card.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(muted)
                        .child(t!("agent.approval.expired").into_owned()),
                )
            })
            .into_any_element(),
        TranscriptRow::Question { .. } => h_flex()
            .gap_2()
            .items_center()
            .child(
                Icon::new(status(StatusTone::Warning))
                    .xsmall()
                    .text_color(warning),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .child(t!("agent.question.title").into_owned()),
            )
            .into_any_element(),
        TranscriptRow::PlanChecklist { checklist } => plan_progress(checklist, cx),
        TranscriptRow::SubAgent { view } => h_flex()
            .gap_2()
            .items_center()
            .child(
                Icon::new(concept(Concept::Assistant))
                    .xsmall()
                    .text_color(secondary),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .child(SharedString::from(view.name.clone())),
            )
            .into_any_element(),
        TranscriptRow::StatusNotice { code, retryable } => {
            let message = crate::i18n::localize_code(code.as_ref(), &serde_json::Map::new());
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(if *retryable {
                        status(StatusTone::Warning)
                    } else {
                        status(StatusTone::Danger)
                    })
                    .xsmall()
                    .text_color(if *retryable { warning } else { danger }),
                )
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .child(SharedString::from(message)),
                )
                .into_any_element()
        }
    }
}

fn image_requests(transcript: &TranscriptModel, scale: f32) -> Vec<ThumbnailRequest> {
    transcript
        .rows()
        .iter()
        .filter_map(|row| match row {
            TranscriptRow::UserMessage { view, .. } => Some(view),
            _ => None,
        })
        .flat_map(|view| {
            cards::message_images(view)
                .into_iter()
                .map(|(_, item)| cards::message_image_request(&item, scale))
        })
        .collect()
}

impl Render for AgentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transcript = self.transcript.clone();
        let composer = self.composer.clone();
        let thumbnails = self.thumbnails.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let unread = self.transcript.read(cx).unread_while_scrolled_up();
        let panel = cx.weak_entity();
        let suggestions_animate = !cx.reduce_motion() && {
            let active = window.is_window_active();
            *window
                .use_keyed_state("agent-suggestions-latch", cx, |_, _| active)
                .read(cx)
        };
        let theme = cx.global::<AppTheme>();
        let surface = theme.colors.surface.panel;
        let padding = theme.style.space.panel_padding;
        let panel_radius = theme.style.radius.panel;
        let panel_border = theme.style.border.panel_outline;
        let panel_border_color = theme.colors.border.subtle;
        let panel_shadow = theme.shadow(Elevation::Panel);
        let jump_label = if unread > 0 {
            SharedString::from(t!("agent.transcript.new_content", count = unread))
        } else {
            SharedString::from(t!("agent.composer.jump_latest"))
        };
        let rows = MessageScroller::new(
            "agent-transcript",
            self.transcript.read(cx).scroller().clone(),
            {
                let transcript = transcript.clone();
                let composer = composer.clone();
                let thumbnails = thumbnails.clone();
                let handle = handle.clone();
                let panel = panel.clone();
                move |index, window, cx| {
                    let row = transcript.read(cx).rows().get(index).cloned();
                    let Some(row) = row else {
                        return div().into_any_element();
                    };
                    div()
                        .id(row_element_id(&row))
                        .px(padding)
                        .pt(padding)
                        .min_w_0()
                        .child(render_row(
                            &row,
                            &RowRenderContext {
                                transcript: &transcript,
                                composer: &composer,
                                thumbnails: &thumbnails,
                                panel: &panel,
                                app: &handle,
                                window: &*window,
                                suggestions_animate,
                            },
                            cx,
                        ))
                        .into_any_element()
                }
            },
        )
        .scrollbar(true)
        .jump_button(true)
        .with_jump_button_label(SharedString::from(t!("agent.composer.jump_latest")))
        .with_jump_button_renderer(move |button| {
            button
                .small()
                .icon(Icon::new(IconName::ArrowDown))
                .label(jump_label)
        })
        .with_bottom_fade(surface)
        .flex_1()
        .min_h_0();

        let interest_transcript = self.transcript.clone();
        let interest_cache = self.thumbnails.clone();
        let error = self.render_error(cx);

        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(surface)
            .rounded(panel_radius)
            .border(panel_border)
            .border_color(panel_border_color)
            .shadow(panel_shadow)
            .on_children_prepainted(move |_, window, cx| {
                let requests = image_requests(interest_transcript.read(cx), window.scale_factor());
                let cache = interest_cache.clone();
                window.defer(cx, move |window, cx| {
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(requests, Vec::new(), window, cx);
                    });
                });
            })
            .child(self.render_header(cx))
            .child(rows)
            .when(!self.approvals.is_empty(), |view| {
                view.child(self.render_approvals(cx))
            })
            .children(error)
            .child(self.composer.clone())
            .child(self.reference_details.clone())
    }
}

fn skill_command_text(skill_name: &str) -> String {
    format!("/skill:{skill_name} ")
}

#[cfg(test)]
mod tests {
    use super::{error_tone, retry_seconds, tick_retry_remaining};
    use crate::design::StatusTone;
    use app::AppError;

    #[test]
    fn skill_command_ends_with_a_space() {
        assert_eq!(super::skill_command_text("outline"), "/skill:outline ");
    }

    #[test]
    fn retry_seconds_reads_the_provider_delay() {
        let error = AppError::builder(app::ErrorCode::from_static("providers.rate_limited"))
            .retryable(true)
            .param("retry_after_seconds", 32_i64)
            .build();
        assert_eq!(retry_seconds(&error), Some(32));
        let without_delay =
            AppError::builder(app::ErrorCode::from_static("providers.rate_limited"))
                .retryable(true)
                .build();
        assert_eq!(retry_seconds(&without_delay), None);
    }

    #[test]
    fn retry_countdown_stops_at_zero() {
        let mut remaining = 2;
        assert!(tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 1);
        assert!(!tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 0);
        assert!(!tick_retry_remaining(&mut remaining));
        assert_eq!(remaining, 0);
    }

    #[test]
    fn offline_and_rate_limit_errors_use_the_warning_tone() {
        for code in ["providers.network", "providers.rate_limited"] {
            let error = AppError::builder(app::ErrorCode::from_static(code)).build();
            assert_eq!(error_tone(&error), StatusTone::Warning, "{code}");
        }
        for code in ["providers.unauthorized", "providers.server_error"] {
            let error = AppError::builder(app::ErrorCode::from_static(code)).build();
            assert_eq!(error_tone(&error), StatusTone::Danger, "{code}");
        }
    }
}
