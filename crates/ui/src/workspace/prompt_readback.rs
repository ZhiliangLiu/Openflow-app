use gpui_kit::base::{TestTextExt as _, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use app::{
    AppError, CancellationToken, NodeKey, PromptReadback, PromptReadbackInput, PromptReadbackLine,
    PromptReadbackMismatch, PromptReadbackRequest, PromptReadbackView,
};

use crate::agent::prompt_help::{
    preferred_agent_model, preferred_thinking_level, resolve_agent_selection,
};
use crate::design::{
    Disclosure, InlineAlert, SegmentedControl, SegmentedItem, StatusTone, Surface, SurfaceVariant,
    action_button_sized, typography,
};
use crate::state::{AppState, AppStateEvent, UiPreferences};
use crate::workspace::semantic_inspector::{compiled_prompt_text_view_style, fenced_markdown};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadbackTarget {
    Current,
    Proposal,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadbackSources {
    pub(crate) current: String,
    pub(crate) unsaved: bool,
    pub(crate) settings_unsaved: bool,
    pub(crate) proposal: Option<String>,
    pub(crate) request: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadbackStatus {
    Reading,
    Checking,
    UpToDate,
    OutOfDate,
    NotRead,
}

impl ReadbackStatus {
    fn label(self) -> String {
        match self {
            Self::Reading => t!("prompt_readback.status.reading"),
            Self::Checking => t!("prompt_readback.status.checking"),
            Self::UpToDate => t!("prompt_readback.status.up_to_date"),
            Self::OutOfDate => t!("prompt_readback.status.out_of_date"),
            Self::NotRead => t!("prompt_readback.status.not_read"),
        }
        .into_owned()
    }

    fn is_busy(self) -> bool {
        match self {
            Self::Reading | Self::Checking => true,
            Self::UpToDate | Self::OutOfDate | Self::NotRead => false,
        }
    }
}

pub(crate) struct PromptReadbackPanel {
    app_state: Entity<AppState>,
    prefs: Option<Entity<UiPreferences>>,
    reader_settings: (Option<(String, String)>, String),
    node: NodeKey,
    sources: ReadbackSources,
    target: ReadbackTarget,
    expanded: bool,
    view: Option<PromptReadbackView>,
    last: Option<PromptReadback>,
    error: Option<AppError>,
    model_missing: bool,
    checking: bool,
    reading: bool,
    changed_while_reading: bool,
    load: u64,
    cancel: CancellationToken,
    task: Option<Task<()>>,
    _app_state_subscription: Subscription,
    _prefs_observation: Option<Subscription>,
}

impl Drop for PromptReadbackPanel {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl PromptReadbackPanel {
    pub(crate) fn new(
        app_state: Entity<AppState>,
        prefs: Option<Entity<UiPreferences>>,
        node: NodeKey,
        sources: ReadbackSources,
        cx: &mut Context<Self>,
    ) -> Self {
        let app_state_subscription =
            cx.subscribe(&app_state, |panel, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SnapshotReplaced
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::SettingsChanged
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. } => panel.refresh(cx),
                AppStateEvent::ProjectChanged
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::ProjectsListChanged
                | AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::OpenGenerationNode
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::UpdateChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. } => {}
            });
        let prefs_observation = prefs.as_ref().map(|prefs| {
            cx.observe(prefs, |panel, _, cx| {
                let settings = reader_settings(panel.prefs.as_ref(), cx);
                if panel.reader_settings != settings {
                    panel.reader_settings = settings;
                    panel.refresh(cx);
                }
            })
        });
        Self {
            reader_settings: reader_settings(prefs.as_ref(), cx),
            app_state,
            prefs,
            node,
            sources,
            target: ReadbackTarget::Current,
            expanded: false,
            view: None,
            last: None,
            error: None,
            model_missing: false,
            checking: false,
            reading: false,
            changed_while_reading: false,
            load: 0,
            cancel: CancellationToken::new(),
            task: None,
            _app_state_subscription: app_state_subscription,
            _prefs_observation: prefs_observation,
        }
    }

    pub(crate) fn node(&self) -> &NodeKey {
        &self.node
    }

    pub(crate) fn sync(&mut self, sources: ReadbackSources, cx: &mut Context<Self>) {
        if self.sources == sources {
            return;
        }
        let target = self.target;
        let prompt = self.prompt().to_owned();
        self.sources = sources;
        if self.sources.proposal.is_none() {
            self.target = ReadbackTarget::Current;
        }
        let prompt_changed = self.prompt() != prompt;
        if self.target != target || (prompt_changed && target == ReadbackTarget::Proposal) {
            self.restart(cx);
        } else if prompt_changed {
            self.refresh(cx);
        }
        cx.notify();
    }

    fn prompt(&self) -> &str {
        match self.target {
            ReadbackTarget::Current => &self.sources.current,
            ReadbackTarget::Proposal => self.sources.proposal.as_deref().unwrap_or_default(),
        }
    }

    fn status(&self) -> ReadbackStatus {
        if self.reading {
            ReadbackStatus::Reading
        } else if self.checking {
            ReadbackStatus::Checking
        } else if !self.sources.settings_unsaved
            && self.view.as_ref().is_some_and(|view| view.readback().is_some())
        {
            ReadbackStatus::UpToDate
        } else if self.last.is_some() {
            ReadbackStatus::OutOfDate
        } else {
            ReadbackStatus::NotRead
        }
    }

    fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.expanded = expanded;
        self.refresh(cx);
        cx.notify();
    }

    fn set_target(&mut self, target: ReadbackTarget, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.restart(cx);
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.view = None;
        self.last = None;
        self.stop(cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel.cancel();
        self.load = self.load.wrapping_add(1);
        self.task = None;
        self.reading = false;
        self.checking = false;
        self.error = None;
        self.refresh(cx);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.changed_while_reading = true;
        } else if self.expanded {
            self.run(false, cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if !self.reading && !self.sources.settings_unsaved {
            self.run(true, cx);
        }
    }

    fn run(&mut self, read: bool, cx: &mut Context<Self>) {
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
        self.load = self.load.wrapping_add(1);
        if read && self.checking {
            self.view = None;
        }
        self.reading = read;
        self.checking = !read;
        self.changed_while_reading = false;
        self.error = None;
        let load = self.load;
        let cancel = self.cancel.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let preferred = self
            .prefs
            .as_ref()
            .and_then(|prefs| preferred_agent_model(prefs.read(cx)));
        let thinking = self
            .prefs
            .as_ref()
            .and_then(|prefs| preferred_thinking_level(prefs.read(cx), preferred.as_ref()));
        let request = PromptReadbackRequest::new(
            self.node.clone(),
            self.prompt(),
            rust_i18n::locale().to_string(),
        );
        let check_delay = cx.global::<AppTheme>().style.motion.emphasis;
        self.task = Some(cx.spawn(async move |this, cx| {
            if !read {
                cx.background_executor().timer(check_delay).await;
            }
            let result = async {
                let reader = resolve_agent_selection(&handle, preferred, thinking).await?;
                let model_missing = reader.is_none();
                let view = match reader {
                    Some(reader) if read => {
                        handle.read_back_prompt(request, reader, cancel).await?
                    }
                    reader => handle.prompt_readback_view(request, reader, cancel).await?,
                };
                Ok::<_, AppError>((view, model_missing))
            }
            .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.load == load {
                    panel.finish(read, result, cx);
                }
            }) {
                logging::debug!(reason = ?error, "prompt readback update dropped");
            }
        }));
        cx.notify();
    }

    fn finish(
        &mut self,
        read: bool,
        result: Result<(PromptReadbackView, bool), AppError>,
        cx: &mut Context<Self>,
    ) {
        self.reading = false;
        self.checking = false;
        match result {
            Ok((view, model_missing)) => {
                self.model_missing = model_missing;
                if let Some(readback) = view.readback() {
                    self.last = Some(readback.clone());
                }
                self.view = Some(view);
            }
            Err(error) => {
                if !read {
                    self.view = None;
                }
                self.error = Some(error);
            }
        }
        if self.changed_while_reading {
            self.refresh(cx);
        }
        cx.notify();
    }

    fn body(&self, cx: &Context<Self>) -> Div {
        let theme = cx.global::<AppTheme>().clone();
        let status = self.status();
        let caption = |text: String| {
            typography(
                div().w_full().min_w_0(),
                TypographyRole::Caption,
                Size::Small,
                cx,
            )
            .text_color(theme.colors.text.muted)
            .child(SharedString::from(text))
        };
        let action = if self.reading {
            action_button_sized("prompt-readback-cancel", true, Size::Small, cx)
                .secondary()
                .label(t!("prompt_readback.cancel"))
                .on_click(cx.listener(|panel, _, _, cx| panel.stop(cx)))
        } else {
            let mut button = action_button_sized(
                "prompt-readback-read",
                !self.model_missing && !self.sources.settings_unsaved,
                Size::Small,
                cx,
            )
            .secondary()
            .label(t!("prompt_readback.read"))
            .on_click(cx.listener(|panel, _, _, cx| panel.read(cx)));
            if self.sources.settings_unsaved {
                button =
                    button.tooltip(t!("prompt_readback.settings_unsaved").into_owned());
            } else if self.model_missing {
                button = button.tooltip(t!("prompt_readback.no_model_body").into_owned());
            }
            button
        };
        let readback = self
            .view
            .as_ref()
            .and_then(PromptReadbackView::readback)
            .or(self.last.as_ref());
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(caption(t!("prompt_readback.description").into_owned()))
            .when(self.sources.proposal.is_some(), |body| {
                body.child(
                    SegmentedControl::new("prompt-readback-target", self.target)
                        .with_size(Size::Small)
                        .full_width(true)
                        .item(
                            SegmentedItem::text(
                                ReadbackTarget::Current,
                                t!("prompt_readback.target.current").into_owned(),
                            )
                            .id("prompt-readback-target-current"),
                        )
                        .item(
                            SegmentedItem::text(
                                ReadbackTarget::Proposal,
                                t!("prompt_readback.target.proposal").into_owned(),
                            )
                            .id("prompt-readback-target-proposal"),
                        )
                        .on_change(cx.listener(|panel, target, _, cx| {
                            panel.set_target(*target, cx);
                        })),
                )
            })
            .child(caption(match self.target {
                ReadbackTarget::Current if self.sources.unsaved => {
                    t!("prompt_readback.scope.unsaved").into_owned()
                }
                ReadbackTarget::Current => t!("prompt_readback.scope.saved").into_owned(),
                ReadbackTarget::Proposal => t!("prompt_readback.scope.proposal").into_owned(),
            }))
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
                            .when(status.is_busy(), |row| {
                                row.child(Spinner::new().with_size(Size::Small))
                            })
                            .child(
                                typography(div(), TypographyRole::Body, Size::Small, cx)
                                    .id("prompt-readback-status")
                                    .text_color(theme.colors.text.secondary)
                                    .child(SharedString::from(status.label()))
                                    .test_text(status.label()),
                            ),
                    )
                    .when(status != ReadbackStatus::UpToDate, |row| row.child(action)),
            )
            .when(self.sources.settings_unsaved, |body| {
                body.child(caption(t!("prompt_readback.settings_unsaved").into_owned()))
            })
            .when(self.model_missing, |body| {
                body.child(
                    InlineAlert::new(
                        "prompt-readback-no-model",
                        t!("prompt_help.error.no_model_title").into_owned(),
                    )
                    .tone(StatusTone::Warning)
                    .detail(t!("prompt_readback.no_model_body").into_owned()),
                )
            })
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    InlineAlert::new(
                        "prompt-readback-error",
                        crate::i18n::localize_error(error).message,
                    )
                    .tone(StatusTone::Danger),
                )
            })
            .when_some(
                self.view
                    .as_ref()
                    .map(PromptReadbackView::mismatches)
                    .filter(|mismatches| !mismatches.is_empty()),
                |body, mismatches| {
                    body.child(
                        InlineAlert::new(
                            "prompt-readback-mismatches",
                            mismatches
                                .iter()
                                .map(mismatch_text)
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )
                        .title(t!("prompt_readback.mismatch.title").into_owned())
                        .tone(StatusTone::Warning),
                    )
                },
            )
            .when_some(
                self.view.as_ref().and_then(storyboard_note),
                |body, note| body.child(caption(note)),
            )
            .when_some(self.sources.request.clone(), |body, request| {
                body.child(text_block(
                    t!("prompt_readback.your_request").into_owned(),
                    request,
                    None,
                    cx,
                ))
            })
            .when_some(readback, |body, readback| {
                body.child(self.readback_fields(readback, cx))
            })
            .when_some(self.view.as_ref(), |body, view| {
                body.child(compiled_section(view, cx))
            })
    }

    fn readback_fields(&self, readback: &PromptReadback, cx: &App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let storyboard = |field: fn(&project_model::StoryboardRow) -> &str| {
            let rows = self.view.as_ref()?.storyboard();
            let text = rows
                .iter()
                .map(field)
                .filter(|text| !text.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            (!text.is_empty()).then_some(text)
        };
        let field = |label: String, text: Option<String>, storyboard: Option<String>| {
            text_block(
                label,
                text.unwrap_or_else(|| t!("prompt_readback.unknown").into_owned()),
                storyboard,
                cx,
            )
        };
        let owned = |text: Option<&str>| text.map(str::to_owned);
        v_flex()
            .id("prompt-readback-result")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(field(
                t!("prompt_readback.field.join").into_owned(),
                owned(readback.join()),
                storyboard(|row| &row.join),
            ))
            .child(field(
                t!("prompt_readback.field.opening").into_owned(),
                owned(readback.opening()),
                storyboard(|row| &row.opening_state),
            ))
            .child(field(
                t!("prompt_readback.field.action").into_owned(),
                owned(readback.action()),
                storyboard(|row| &row.action),
            ))
            .child(field(
                t!("prompt_readback.field.ending").into_owned(),
                owned(readback.ending()),
                storyboard(|row| &row.ending_state),
            ))
            .child(field(
                t!("prompt_readback.field.contact").into_owned(),
                owned(readback.contact()),
                None,
            ))
            .child(field(
                t!("prompt_readback.field.speaker").into_owned(),
                owned(readback.speaker()),
                None,
            ))
            .child(field(
                t!("prompt_readback.field.dialogue").into_owned(),
                joined(readback.dialogue().iter().map(dialogue_text)),
                storyboard(|row| &row.audio_dialogue),
            ))
            .child(field(
                t!("prompt_readback.field.on_screen_text").into_owned(),
                joined(readback.on_screen_text().iter().cloned()),
                None,
            ))
    }
}

impl Render for PromptReadbackPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let body = self.expanded.then(|| self.body(cx));
        Disclosure::new("prompt-readback")
            .with_size(Size::Small)
            .expanded(self.expanded)
            .summary(
                typography(div(), TypographyRole::Caption, Size::Small, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(t!("prompt_readback.title").into_owned()),
            )
            .on_change(cx.listener(|panel, expanded, _, cx| panel.set_expanded(*expanded, cx)))
            .child(div().w_full().min_w_0().children(body))
    }
}

fn reader_settings(
    prefs: Option<&Entity<UiPreferences>>,
    cx: &App,
) -> (Option<(String, String)>, String) {
    (
        prefs.and_then(|prefs| preferred_agent_model(prefs.read(cx))),
        rust_i18n::locale().to_string(),
    )
}

fn joined(lines: impl Iterator<Item = String>) -> Option<String> {
    let text = lines.collect::<Vec<_>>().join("\n");
    (!text.is_empty()).then_some(text)
}

fn dialogue_text(line: &PromptReadbackLine) -> String {
    match line.speaker() {
        Some(speaker) => t!(
            "prompt_readback.dialogue_line",
            speaker = speaker,
            line = line.text()
        ),
        None => t!("prompt_readback.dialogue_line_unknown", line = line.text()),
    }
    .into_owned()
}

fn mismatch_text(mismatch: &PromptReadbackMismatch) -> String {
    match mismatch {
        PromptReadbackMismatch::StoryboardTextNotInPrompt(text) => {
            t!("prompt_readback.mismatch.storyboard", text = text).into_owned()
        }
        PromptReadbackMismatch::ReadbackTextNotInPrompt(text) => {
            t!("prompt_readback.mismatch.readback", text = text).into_owned()
        }
        PromptReadbackMismatch::PromptTextNotInReadback(text) => {
            t!("prompt_readback.mismatch.prompt", text = text).into_owned()
        }
        _ => String::new(),
    }
}

fn storyboard_note(view: &PromptReadbackView) -> Option<String> {
    let note = if view.storyboard_ambiguous() {
        t!("prompt_readback.storyboard_ambiguous")
    } else if view.storyboard().is_empty() {
        t!("prompt_readback.storyboard_missing")
    } else if view.has_unmarked_storyboard_dialogue() {
        t!("prompt_readback.storyboard_unmarked")
    } else {
        return None;
    };
    Some(note.into_owned())
}

fn input_text(input: &PromptReadbackInput) -> String {
    let role = crate::i18n::input_role_label(input.role())
        .unwrap_or_else(|| t!("canvas.semantic.role.attachment").into_owned());
    let mut text =
        t!("prompt_readback.input", number = input.number(), role = role).into_owned();
    if let Some(frame) = input.frame() {
        text = format!("{text} · {frame}");
    }
    if input.not_generated_yet() {
        text = format!(
            "{text} · {}",
            t!("workspace.inspector.generation.slot_pending")
        );
    }
    text
}

fn text_block(label: String, text: String, storyboard: Option<String>, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .child(
            typography(div(), TypographyRole::Caption, Size::Small, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(label)),
        )
        .child(
            typography(div().w_full().min_w_0(), TypographyRole::Body, Size::Small, cx)
                .text_color(theme.colors.text.primary)
                .child(SharedString::from(text)),
        )
        .when_some(storyboard, |block, storyboard| {
            block.child(
                typography(
                    div().w_full().min_w_0(),
                    TypographyRole::Caption,
                    Size::Small,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .child(SharedString::from(
                    t!("prompt_readback.storyboard", text = storyboard).into_owned(),
                )),
            )
        })
}

fn compiled_section(view: &PromptReadbackView, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .child(
            typography(div(), TypographyRole::Caption, Size::Small, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("prompt_readback.compiled").into_owned()),
        )
        .child(
            Surface::new()
                .variant(SurfaceVariant::Inset)
                .w_full()
                .min_w_0()
                .child(
                    TextView::markdown(
                        "prompt-readback-compiled",
                        fenced_markdown(view.compiled_text()),
                    )
                    .selectable(true)
                    .style(compiled_prompt_text_view_style(cx))
                    .w_full()
                    .min_w_0(),
                ),
        )
        .children(view.inputs().iter().map(|input| {
            typography(div(), TypographyRole::Metadata, Size::Small, cx)
                .text_color(theme.colors.text.muted)
                .child(SharedString::from(input_text(input)))
        }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use app::test_support::{ScriptedTextProvider, ScriptedTextStep, TestAppHarness, TextEvent};

    use super::*;

    const REPLY: &str = r#"{"join":null,"opening":"她站着","action":null,"ending":null,"contact":null,"speaker":null,"dialogue":[],"onScreenText":[]}"#;

    struct Project {
        runtime: tokio::runtime::Runtime,
        harness: TestAppHarness,
        provider: Arc<ScriptedTextProvider>,
        state: Entity<AppState>,
        _directory: tempfile::TempDir,
    }

    fn start_project(cx: &mut TestAppContext) -> Project {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        let provider = Arc::new(ScriptedTextProvider::new());
        for _ in 0..2 {
            provider.push_step(ScriptedTextStep::events(vec![
                TextEvent::TextDelta {
                    block_id: "reply".to_owned(),
                    text: REPLY.to_owned(),
                },
                TextEvent::Finished {
                    reason: app::FinishReason::Stop,
                },
            ]));
        }
        harness.install_text_provider(provider.clone());
        runtime.block_on(async {
            handle
                .create_semantic_project(app::NewSemanticProject::new(
                    directory.path().to_path_buf(),
                    "Readback",
                ))
                .await
                .expect("project created");
            let path = app::WorkspacePath::parse("canvases/main/nodes/clip.xml").expect("path");
            handle
                .write_project_file(
                    &path,
                    "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>She waits.</prompt>\n</video-gen>\n",
                    None,
                )
                .await
                .expect("node written");
            handle
                .refresh_semantic_snapshot()
                .await
                .expect("snapshot refreshed");
            let settings = handle.settings().await.expect("settings");
            let config = app::ProviderConfig::new(
                "local-test",
                "https://example.com/v1".parse().expect("url"),
                app::Protocol::OpenAiCompletions,
            )
            .with_models(vec![app::ModelConfig::new("test-model", "Test Model")]);
            handle
                .apply_text_provider_settings(
                    settings.revision().clone(),
                    app::TextProviderChange::Upsert {
                        config,
                        api_key: Some("test-key".to_owned()),
                    },
                )
                .await
                .expect("text provider settings");
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle, cx)));
        Project {
            runtime,
            harness,
            provider,
            state,
            _directory: directory,
        }
    }

    fn sources(current: &str, proposal: Option<&str>) -> ReadbackSources {
        ReadbackSources {
            current: current.to_owned(),
            unsaved: false,
            settings_unsaved: false,
            proposal: proposal.map(str::to_owned),
            request: None,
        }
    }

    fn wait_for(
        project: &Project,
        window: &mut VisualTestContext,
        panel: &Entity<PromptReadbackPanel>,
        status: ReadbackStatus,
    ) {
        let check_delay =
            window.update(|_, cx| cx.global::<AppTheme>().style.motion.emphasis);
        for _ in 0..600 {
            window.background_executor.advance_clock(check_delay);
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).status() == status) {
                return;
            }
            project.runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        panic!("readback status {status:?} not reached");
    }

    #[gpui_kit::test]
    fn readings_start_on_demand_and_follow_the_selected_prompt(cx: &mut TestAppContext) {
        let project = start_project(cx);
        let node = NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
            app::SymbolId::parse("clip").expect("node"),
        );
        let state = project.state.clone();
        let (panel, window) = cx.add_window_view(|_, cx| {
            PromptReadbackPanel::new(state, None, node, sources("She waits.", None), cx)
        });
        let requests = || project.provider.recorded_requests().len();
        window.update(|_, cx| panel.update(cx, |panel, cx| panel.set_expanded(true, cx)));
        wait_for(&project, window, &panel, ReadbackStatus::NotRead);
        assert_eq!(requests(), 0);

        window.update(|_, cx| panel.update(cx, |panel, cx| panel.read(cx)));
        wait_for(&project, window, &panel, ReadbackStatus::UpToDate);
        assert_eq!(requests(), 1);

        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.sync(sources("She runs.", Some("She leaves.")), cx);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::OutOfDate);
        assert_eq!(requests(), 1);

        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_target(ReadbackTarget::Proposal, cx);
                assert!(panel.last.is_none());
                panel.read(cx);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::UpToDate);
        assert_eq!(requests(), 2);
        window.update(|_, cx| {
            let view = panel.read(cx).view.clone().expect("proposal view");
            assert_eq!(view.compiled_text(), "She leaves.");
        });

        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.sync(sources("She runs.", Some("She hides.")), cx);
                assert!(panel.view.is_none() && panel.last.is_none());
                panel.sync(sources("She leaves.", None), cx);
                assert_eq!(panel.target, ReadbackTarget::Current);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::UpToDate);
        assert_eq!(requests(), 2);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn unsaved_settings_and_failed_readings_never_look_up_to_date(cx: &mut TestAppContext) {
        let project = start_project(cx);
        let node = NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
            app::SymbolId::parse("clip").expect("node"),
        );
        let state = project.state.clone();
        let (panel, window) = cx.add_window_view(|_, cx| {
            PromptReadbackPanel::new(state, None, node, sources("She waits.", None), cx)
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_expanded(true, cx);
                panel.read(cx);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::UpToDate);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                let unsaved = ReadbackSources {
                    settings_unsaved: true,
                    ..sources("She waits.", None)
                };
                panel.sync(unsaved, cx);
                assert_eq!(panel.status(), ReadbackStatus::OutOfDate);
                panel.read(cx);
                assert_eq!(panel.status(), ReadbackStatus::OutOfDate);
                panel.sync(sources("She waits.", None), cx);
                assert_eq!(panel.status(), ReadbackStatus::UpToDate);

                panel.sync(sources("She runs.", None), cx);
                assert_eq!(panel.status(), ReadbackStatus::Checking);
                panel.read(cx);
                let error = AppError::new(app::ErrorCode::from_static(
                    "app.prompt_readback_invalid",
                ));
                panel.finish(true, Err(error), cx);
                assert_eq!(panel.status(), ReadbackStatus::OutOfDate);
            });
        });
        assert_eq!(project.provider.recorded_requests().len(), 1);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn a_reading_overtaken_by_an_edit_is_marked_out_of_date(cx: &mut TestAppContext) {
        let project = start_project(cx);
        let node = NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
            app::SymbolId::parse("clip").expect("node"),
        );
        let state = project.state.clone();
        let (panel, window) = cx.add_window_view(|_, cx| {
            PromptReadbackPanel::new(state, None, node, sources("She waits.", None), cx)
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_expanded(true, cx);
                panel.read(cx);
                panel.sync(sources("She runs.", None), cx);
                assert_eq!(panel.status(), ReadbackStatus::Reading);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::OutOfDate);
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.read(cx);
                panel.stop(cx);
                assert_ne!(panel.status(), ReadbackStatus::Reading);
            });
        });
        wait_for(&project, window, &panel, ReadbackStatus::OutOfDate);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }
}
