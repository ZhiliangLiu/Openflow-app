use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{AnyWindowHandle, AppContext as _, *};
use rust_i18n::t;
use theme::{AppTheme, Category, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt as _, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppMenu, AppMenuItem, EmptyState, EmptyStateVariant, IconButton, InlineAlert, SectionHeader,
    SettingRow, StatusBadge, StatusTone, Surface, SwitchField, action_button, typography,
};
use crate::i18n::localize_error;
use crate::plugin_ui;
use crate::shell::root::{Navigate, Route};
use crate::state::app_state::PluginAvailability;
use crate::state::{AppState, AppStateEvent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PluginPageLoad {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed,
}

#[derive(Clone, Debug)]
pub struct PluginPageError {
    message: SharedString,
    detail: Option<SharedString>,
}

impl PluginPageError {
    fn from_app(error: &app::AppError) -> Self {
        let localized = localize_error(error);
        Self {
            message: localized.message.into(),
            detail: localized.external_quote.map(SharedString::from),
        }
    }
}

struct PluginRowFocus {
    configure: FocusHandle,
    menu: FocusHandle,
}

#[derive(Clone, Copy, Debug)]
struct AssistantContributionCopy {
    kind: app::AssistantContribution,
    label_key: &'static str,
    description_key: &'static str,
    permission: Option<&'static str>,
}

const ASSISTANT_CONTRIBUTION_COPY: [AssistantContributionCopy; 12] = [
    AssistantContributionCopy {
        kind: app::AssistantContribution::Skills,
        label_key: "plugins.assistant.skills.label",
        description_key: "plugins.assistant.skills.description",
        permission: None,
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Teams,
        label_key: "plugins.assistant.teams.label",
        description_key: "plugins.assistant.teams.description",
        permission: None,
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Sections,
        label_key: "plugins.assistant.sections.label",
        description_key: "plugins.assistant.sections.description",
        permission: Some("assistant_prompt"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::ReplaceAll,
        label_key: "plugins.assistant.replace_all.label",
        description_key: "plugins.assistant.replace_all.description",
        permission: Some("assistant_prompt_replace"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Tools,
        label_key: "plugins.assistant.tools.label",
        description_key: "plugins.assistant.tools.description",
        permission: Some("assistant_tools"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Commands,
        label_key: "plugins.assistant.commands.label",
        description_key: "plugins.assistant.commands.description",
        permission: Some("assistant_commands"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::BeforeTurn,
        label_key: "plugins.assistant.before_turn.label",
        description_key: "plugins.assistant.before_turn.description",
        permission: Some("assistant_input"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::AfterAssistant,
        label_key: "plugins.assistant.after_assistant.label",
        description_key: "plugins.assistant.after_assistant.description",
        permission: Some("assistant_observe"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Request,
        label_key: "plugins.assistant.contribution.request.label",
        description_key: "plugins.assistant.contribution.request.description",
        permission: Some("assistant_step"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::StreamGate,
        label_key: "plugins.assistant.contribution.stream_gate.label",
        description_key: "plugins.assistant.contribution.stream_gate.description",
        permission: Some("assistant_stream"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::ToolResults,
        label_key: "plugins.assistant.contribution.tool_results.label",
        description_key: "plugins.assistant.contribution.tool_results.description",
        permission: Some("assistant_tool_results"),
    },
    AssistantContributionCopy {
        kind: app::AssistantContribution::Surfaces,
        label_key: "plugins.assistant.contribution.surfaces.label",
        description_key: "plugins.assistant.contribution.surfaces.description",
        permission: Some("assistant_surface"),
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct AssistantContributionRow {
    kind: app::AssistantContribution,
    label_key: &'static str,
    description_key: &'static str,
    enabled: bool,
    authorized: bool,
    disabled_permission: Option<&'static str>,
}

struct AssistantOrderRow {
    plugin: app::PluginId,
    name: SharedString,
    meta: SharedString,
    enabled: bool,
}

fn assistant_contribution_copy(
    kind: app::AssistantContribution,
) -> Option<&'static AssistantContributionCopy> {
    ASSISTANT_CONTRIBUTION_COPY
        .iter()
        .find(|copy| copy.kind == kind)
}

fn assistant_contribution_rows(
    states: &[app::ContributionState],
) -> Vec<AssistantContributionRow> {
    states
        .iter()
        .filter_map(|state| {
            let copy = assistant_contribution_copy(state.kind())?;
            Some(AssistantContributionRow {
                kind: copy.kind,
                label_key: copy.label_key,
                description_key: copy.description_key,
                enabled: state.enabled(),
                authorized: state.authorized(),
                disabled_permission: if state.authorized() {
                    None
                } else {
                    copy.permission
                },
            })
        })
        .collect()
}

fn assistant_disabled_reason(kind: app::AssistantContribution) -> Option<SharedString> {
    let copy = assistant_contribution_copy(kind)?;
    let message = if let Some(permission) = copy.permission {
        let permission = crate::plugin_ui::permission_text(permission).to_string();
        t!(
            "plugins.assistant.permission_missing",
            permission = permission
        )
        .into_owned()
    } else {
        t!("plugins.assistant.permission_missing_generic").into_owned()
    };
    Some(SharedString::from(message))
}

fn assistant_replace_conflict_note(conflicts: bool) -> Option<SharedString> {
    conflicts.then(|| SharedString::from(t!("plugins.assistant.replace_conflict").into_owned()))
}

fn assistant_contribution_uses_hook(kind: app::AssistantContribution) -> bool {
    match kind {
        app::AssistantContribution::Skills
        | app::AssistantContribution::Teams
        | app::AssistantContribution::Tools
        | app::AssistantContribution::Commands
        | app::AssistantContribution::Surfaces => false,
        app::AssistantContribution::Sections
        | app::AssistantContribution::ReplaceAll
        | app::AssistantContribution::BeforeTurn
        | app::AssistantContribution::AfterAssistant
        | app::AssistantContribution::Request
        | app::AssistantContribution::StreamGate
        | app::AssistantContribution::ToolResults => true,
    }
}

fn assistant_uses_hook(view: &app::PluginAssistantView) -> bool {
    view.contributions()
        .iter()
        .any(|state| assistant_contribution_uses_hook(state.kind()))
}

fn assistant_hook_status_copy(
    status: &app::PluginAssistantHookStatus,
) -> (StatusTone, &'static str, &'static str, bool) {
    match status {
        app::PluginAssistantHookStatus::Active => (
            StatusTone::Success,
            "plugins.assistant.hook.active",
            "plugins.assistant.hook.active_description",
            false,
        ),
        app::PluginAssistantHookStatus::Inactive => (
            StatusTone::Neutral,
            "plugins.assistant.hook.inactive",
            "plugins.assistant.hook.inactive_description",
            false,
        ),
        app::PluginAssistantHookStatus::Faulted { .. } => (
            StatusTone::Danger,
            "plugins.assistant.hook.faulted",
            "plugins.assistant.hook.faulted_description",
            true,
        ),
        app::PluginAssistantHookStatus::ResourceLimited => (
            StatusTone::Warning,
            "plugins.assistant.hook.resource_limited",
            "plugins.assistant.hook.resource_limited_description",
            false,
        ),
        _ => (
            StatusTone::Neutral,
            "plugins.assistant.hook.inactive",
            "plugins.assistant.hook.inactive_description",
            false,
        ),
    }
}

pub struct PluginsSettingsPage {
    app_state: Entity<AppState>,
    selected: Option<app::PluginId>,
    snapshot: Option<app::PluginSettingsView>,
    generation: Option<app::PluginGeneration>,
    revision: u64,
    locale: String,
    load_sequence: u64,
    snapshot_sequence: u64,
    plugin_busy: bool,
    inputs: HashMap<String, Entity<InputState>>,
    input_values: HashMap<String, String>,
    input_subscriptions: HashMap<String, Subscription>,
    pending: Option<app::UiId>,
    load: PluginPageLoad,
    error: Option<PluginPageError>,
    row_focus: HashMap<app::PluginId, PluginRowFocus>,
    busy: HashSet<app::PluginId>,
    assistant_view: Option<app::PluginAssistantView>,
    assistant_order: Vec<app::PluginId>,
    assistant_busy: bool,
    assistant_order_busy: bool,
    assistant_error: Option<PluginPageError>,
    page_focus: FocusHandle,
    restore_focus: Option<FocusHandle>,
    window_handle: Option<AnyWindowHandle>,
    _subscriptions: Vec<Subscription>,
}

impl PluginsSettingsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page_focus = cx.focus_handle().tab_stop(true);
        let mut page = Self {
            app_state: app_state.clone(),
            selected: None,
            snapshot: None,
            generation: None,
            revision: 0,
            locale: String::new(),
            load_sequence: 0,
            snapshot_sequence: 0,
            plugin_busy: false,
            inputs: HashMap::new(),
            input_values: HashMap::new(),
            input_subscriptions: HashMap::new(),
            pending: None,
            load: PluginPageLoad::Idle,
            error: None,
            row_focus: HashMap::new(),
            busy: HashSet::new(),
            assistant_view: None,
            assistant_order: Vec::new(),
            assistant_busy: false,
            assistant_order_busy: false,
            assistant_error: None,
            page_focus,
            restore_focus: None,
            window_handle: Some(window.window_handle()),
            _subscriptions: Vec::new(),
        };
        page.sync_row_focus(cx);
        page.refresh_assistant_order(cx);
        page._subscriptions.push(
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::PluginsChanged | AppStateEvent::SnapshotReplaced => {
                        this.sync_row_focus(cx);
                        let selected_active = this.selected.as_ref().is_some_and(|selected| {
                            this.app_state
                                .read(cx)
                                .plugins()
                                .iter()
                                .any(|plugin| plugin.plugin() == selected && plugin.enabled())
                        });
                        if this.selected.is_some() && !selected_active {
                            this.clear(cx);
                        } else if matches!(event, AppStateEvent::SnapshotReplaced)
                            && this.selected.is_some()
                            && this.pending.is_none()
                        {
                            this.reload(cx);
                        }
                        this.refresh_assistant_view(cx);
                        this.refresh_assistant_order(cx);
                        cx.notify();
                    }
                    AppStateEvent::PluginSettingsChanged { plugin } => {
                        if this.selected.as_ref() == Some(plugin) && this.pending.is_none() {
                            this.reload(cx);
                        }
                        this.refresh_assistant_view(cx);
                        this.refresh_assistant_order(cx);
                        cx.notify();
                    }
                    AppStateEvent::PluginActivityChanged {
                        plugin,
                        reload_settings,
                    } => {
                        if *reload_settings && this.selected.as_ref() == Some(plugin) {
                            this.reload(cx);
                        }
                        this.refresh_assistant_view(cx);
                        this.refresh_assistant_order(cx);
                        cx.notify();
                    }
                    AppStateEvent::SettingsChanged => {
                        if this.selected.is_some() && rust_i18n::locale().to_string() != this.locale
                        {
                            this.reload(cx);
                        }
                        cx.notify();
                    }
                    AppStateEvent::ProjectChanged
                    | AppStateEvent::ProjectsListChanged
                    | AppStateEvent::DocumentChanged
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::PendingInteractionsUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::LocalModelsChanged
                    | AppStateEvent::UpdateChanged
                    | AppStateEvent::RepositoryChanged
                    | AppStateEvent::TrashChanged
                    | AppStateEvent::PluginNodeStatusChanged { .. }
                    | AppStateEvent::SessionOpenRequested
                    | AppStateEvent::OpenGenerationNode => {}
                },
            ),
        );
        page
    }

    fn refresh_assistant_view(&mut self, cx: &App) {
        self.assistant_view = self.selected.as_ref().and_then(|plugin| {
            self.app_state
                .read(cx)
                .handle()
                .plugin_assistant_view(plugin)
                .ok()
        });
    }

    fn refresh_assistant_order(&mut self, cx: &App) {
        self.assistant_order = self
            .app_state
            .read(cx)
            .handle()
            .plugin_assistant_order()
            .unwrap_or_default();
    }

    fn sync_row_focus(&mut self, cx: &App) {
        let plugin_ids = self
            .app_state
            .read(cx)
            .plugins()
            .iter()
            .map(|plugin| plugin.plugin().clone())
            .collect::<Vec<_>>();
        self.row_focus
            .retain(|plugin, _| plugin_ids.iter().any(|id| id == plugin));
        for plugin in plugin_ids {
            self.row_focus
                .entry(plugin)
                .or_insert_with(|| PluginRowFocus {
                    configure: cx.focus_handle(),
                    menu: cx.focus_handle(),
                });
        }
    }

    fn summary(&self, cx: &App, plugin: &app::PluginId) -> Option<app::InstalledPlugin> {
        self.app_state
            .read(cx)
            .plugins()
            .iter()
            .find(|summary| summary.plugin() == plugin)
            .cloned()
    }

    pub fn open_plugin(
        &mut self,
        id: app::PluginId,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected.as_ref() == Some(&id) {
            self.focus_page(window, cx);
            return;
        }
        let has_settings_page = self
            .summary(cx, &id)
            .is_some_and(|summary| summary.settings_page());
        self.selected = Some(id);
        self.restore_focus = Some(restore);
        self.snapshot = None;
        self.generation = None;
        self.revision = 0;
        self.pending = None;
        self.error = None;
        self.plugin_busy = false;
        self.assistant_busy = false;
        self.assistant_error = None;
        self.load = PluginPageLoad::Loading;
        self.clear_inputs();
        self.refresh_assistant_view(cx);
        if has_settings_page {
            self.reload(cx);
        } else {
            self.load = PluginPageLoad::Ready;
        }
        self.focus_page(window, cx);
        cx.notify();
    }

    pub fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.page_focus.clone();
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    pub fn close_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(cx);
        if let Some(focus) = self.restore_focus.take() {
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.load_sequence = self.load_sequence.saturating_add(1);
        self.selected = None;
        self.snapshot = None;
        self.generation = None;
        self.revision = 0;
        self.pending = None;
        self.load = PluginPageLoad::Idle;
        self.error = None;
        self.plugin_busy = false;
        self.assistant_view = None;
        self.assistant_busy = false;
        self.assistant_error = None;
        self.clear_inputs();
        cx.notify();
    }

    fn clear_inputs(&mut self) {
        self.inputs.clear();
        self.input_values.clear();
        self.input_subscriptions.clear();
    }

    pub fn page_title(&self, cx: &App) -> Option<SharedString> {
        let selected = self.selected.as_ref()?;
        Some(
            self.summary(cx, selected)
                .map(|summary| SharedString::from(summary.name().to_owned()))
                .unwrap_or_else(|| SharedString::from(selected.as_str().to_owned())),
        )
    }

    pub fn is_detail(&self) -> bool {
        self.selected.is_some()
    }

    pub fn is_ready(&self) -> bool {
        self.load == PluginPageLoad::Ready
    }

    pub fn snapshot_open_plugin(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plugin = app::PluginId::parse(id).map_err(|error| format!("{error:?}"))?;
        let restore = self.page_focus.clone();
        self.open_plugin(plugin, restore, window, cx);
        Ok(())
    }

    pub fn snapshot_set_plugin_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return;
        }
        self.plugin_busy = busy;
        self.pending = None;
        self.load = PluginPageLoad::Ready;
        if busy {
            self.clear_inputs();
        }
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.selected.clone() else {
            return;
        };
        let Some(summary) = self.summary(cx, &selected) else {
            self.clear(cx);
            return;
        };
        if !summary.settings_page() {
            self.snapshot = None;
            self.pending = None;
            self.error = None;
            self.load = PluginPageLoad::Ready;
            cx.notify();
            return;
        }
        let Some(window_handle) = self.window_handle else {
            logging::warn!("plugin settings load requested without a window");
            return;
        };
        if self.snapshot.is_none() {
            self.load = PluginPageLoad::Loading;
        }
        self.pending = None;
        self.error = None;
        let locale = rust_i18n::locale().to_string();
        self.locale = locale.clone();
        self.load_sequence = self.load_sequence.saturating_add(1);
        let sequence = self.load_sequence;
        let query = app::PluginSettingsQuery::new(selected.clone(), summary.generation(), locale);
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .plugin_settings_view(query, app::CancellationToken::new())
                .await;
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, move |page, cx| {
                    if page.load_sequence != sequence || page.selected.as_ref() != Some(&selected) {
                        return;
                    }
                    match result {
                        Ok(view) => page.accept_snapshot(view, window, cx),
                        Err(error) => {
                            page.pending = None;
                            page.load = PluginPageLoad::Failed;
                            page.error = Some(PluginPageError::from_app(&error));
                            cx.notify();
                        }
                    }
                });
            }) {
                logging::warn!(reason = ?error, "plugin settings load window unavailable");
            }
        })
        .detach();
    }

    fn accept_snapshot(
        &mut self,
        view: app::PluginSettingsView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if view.locale() != self.locale || self.locale != rust_i18n::locale().to_string() {
            self.pending = None;
            cx.notify();
            return;
        }
        let generation = view.generation().value();
        let current_generation = self.generation.map(|value| value.value()).unwrap_or(0);
        if generation < current_generation {
            self.pending = None;
            cx.notify();
            return;
        }
        if view.busy() {
            self.generation = Some(view.generation());
            self.revision = view.revision();
            self.locale = view.locale().to_owned();
            self.snapshot_sequence = self.snapshot_sequence.wrapping_add(1);
            self.plugin_busy = true;
            self.snapshot = Some(view);
            self.pending = None;
            self.load = PluginPageLoad::Ready;
            self.error = None;
            self.clear_inputs();
            cx.notify();
            return;
        }
        if generation == current_generation && view.revision() < self.revision {
            self.pending = None;
            cx.notify();
            return;
        }
        if !self.plugin_busy
            && self.pending.is_none()
            && self.snapshot.is_some()
            && generation == current_generation
            && view.revision() == self.revision
            && !self.locale.is_empty()
            && self.locale == rust_i18n::locale().to_string()
        {
            self.pending = None;
            cx.notify();
            return;
        }
        let Some(tree) = view.tree() else {
            self.pending = None;
            self.error = Some(PluginPageError {
                message: t!("settings.plugins.invalid").into_owned().into(),
                detail: None,
            });
            self.load = if self.snapshot.is_some() {
                PluginPageLoad::Ready
            } else {
                PluginPageLoad::Failed
            };
            cx.notify();
            return;
        };
        let resolved = plugin_ui::ui_tree_text_is_resolved(tree.as_ref(), &|key| {
            resolved_label(&view, key)
        });
        if !resolved || plugin_ui::validate_ui_tree(tree.as_ref()).is_err() {
            self.pending = None;
            self.error = Some(PluginPageError {
                message: t!("settings.plugins.invalid").into_owned().into(),
                detail: None,
            });
            self.load = if self.snapshot.is_some() {
                PluginPageLoad::Ready
            } else {
                PluginPageLoad::Failed
            };
            cx.notify();
            return;
        }
        self.generation = Some(view.generation());
        self.revision = view.revision();
        self.locale = view.locale().to_owned();
        self.snapshot_sequence = self.snapshot_sequence.wrapping_add(1);
        self.plugin_busy = false;
        self.sync_inputs(tree.as_ref(), window, cx);
        self.snapshot = Some(view);
        self.pending = None;
        self.load = PluginPageLoad::Ready;
        self.error = None;
        let focused = window.focused(cx);
        if focused
            .as_ref()
            .is_none_or(|focus| !focus.is_rendered(window))
        {
            let page_focus = self.page_focus.clone();
            window.defer(cx, move |window, cx| page_focus.focus(window, cx));
        }
        cx.notify();
    }

    fn sync_inputs(&mut self, tree: &app::UiTree, window: &mut Window, cx: &mut Context<Self>) {
        let entries = plugin_ui::collect_text_inputs(tree)
            .into_iter()
            .map(|(id, value, disabled)| (id.clone(), value.to_owned(), disabled))
            .collect::<Vec<_>>();
        let ids = entries
            .iter()
            .map(|(id, _, _)| id.as_str().to_owned())
            .collect::<HashSet<_>>();
        let pending = self.pending.as_ref().map(|id| id.as_str().to_owned());
        self.inputs.retain(|id, _| ids.contains(id));
        self.input_values.retain(|id, _| ids.contains(id));
        self.input_subscriptions.retain(|id, _| ids.contains(id));
        for (id, value, _disabled) in entries {
            let key = id.as_str().to_owned();
            if !self.inputs.contains_key(&key) {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).default_value(SharedString::from(value.clone()))
                });
                let component = id.clone();
                let subscription = cx.subscribe_in(
                    &input,
                    window,
                    move |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            this.commit_input(&component, window, cx);
                        }
                        InputEvent::Change | InputEvent::Focus => cx.notify(),
                    },
                );
                self.inputs.insert(key.clone(), input);
                self.input_subscriptions.insert(key.clone(), subscription);
            } else if let Some(input) = self.inputs.get(&key) {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                let committed = pending.as_deref() == Some(key.as_str());
                if (committed || !focused) && input.read(cx).value().as_ref() != value.as_str() {
                    input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
                }
            }
            self.input_values.insert(key, value);
        }
    }

    fn commit_input(&mut self, id: &app::UiId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.inputs.get(id.as_str()) else {
            return;
        };
        let value = input.read(cx).value().to_string();
        if self.input_values.get(id.as_str()) == Some(&value) {
            return;
        }
        self.send_event(
            id.clone(),
            app::UiEventKind::Commit,
            app::UiEventValue::Text(value),
            window,
            cx,
        );
    }

    fn send_draft(
        &mut self,
        draft: plugin_ui::PluginUiEventDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_event(draft.component, draft.kind, draft.value, window, cx);
    }

    fn send_event(
        &mut self,
        component: app::UiId,
        kind: app::UiEventKind,
        value: app::UiEventValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some() || self.plugin_busy {
            return;
        }
        let Some(view) = self.snapshot.as_ref() else {
            return;
        };
        if view.busy() || view.tree().is_none() {
            return;
        }
        let Some(plugin) = self.selected.clone() else {
            return;
        };
        let revision = view.revision();
        let generation = view.generation();
        let sequence = self.load_sequence;
        let expected_plugin = plugin.clone();
        self.pending = Some(component.clone());
        let event = app::UiEvent::new(revision, component, kind, value);
        let settings_event = app::PluginSettingsEvent::new(plugin, generation, revision, event);
        let handle = self.app_state.read(cx).handle().clone();
        let window_handle = window.window_handle();
        self.window_handle = Some(window_handle);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .plugin_settings_event(settings_event, app::CancellationToken::new())
                .await;
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Err(error) = cx.update_window(window_handle, move |_, window, cx| {
                this.update(cx, move |page, cx| {
                    if page.load_sequence != sequence
                        || page.selected.as_ref() != Some(&expected_plugin)
                    {
                        return;
                    }
                    match result {
                        Ok(view) => page.accept_snapshot(view, window, cx),
                        Err(error) => {
                            page.pending = None;
                            page.error = Some(PluginPageError::from_app(&error));
                            cx.notify();
                        }
                    }
                });
            }) {
                logging::warn!(reason = ?error, "plugin settings event window unavailable");
            }
        })
        .detach();
    }

    fn set_enabled(&mut self, plugin: app::PluginId, enabled: bool, cx: &mut Context<Self>) {
        if !self.busy.insert(plugin.clone()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let generation = match plugin_ui::plugin_inventory_generation(&handle, &plugin) {
            Ok(generation) => generation,
            Err(error) => {
                self.busy.remove(&plugin);
                self.error = Some(PluginPageError::from_app(&error));
                cx.notify();
                return;
            }
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .set_plugin_enabled(app::PluginEnableRequest::new(
                    plugin.clone(),
                    generation,
                    enabled,
                ))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.busy.remove(&plugin);
                    if let Err(error) = result {
                        page.error = Some(PluginPageError::from_app(&error));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_assistant_contribution(
        &mut self,
        plugin: app::PluginId,
        kind: app::AssistantContribution,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.assistant_busy {
            return;
        }
        self.assistant_busy = true;
        self.assistant_error = None;
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .set_plugin_assistant_contribution(&plugin, kind, enabled)
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.assistant_busy = false;
                    match result {
                        Ok(view) => {
                            if page.selected.as_ref() == Some(&plugin) {
                                page.assistant_view = Some(view);
                                page.assistant_error = None;
                            }
                        }
                        Err(error) => {
                            if page.selected.as_ref() == Some(&plugin) {
                                page.assistant_error =
                                    Some(PluginPageError::from_app(&error));
                            } else {
                                logging::warn!(
                                    error.code = %error.code(),
                                    "plugin assistant contribution update failed"
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn re_enable_assistant_hooks(&mut self, plugin: app::PluginId, cx: &mut Context<Self>) {
        if self.assistant_busy {
            return;
        }
        self.assistant_busy = true;
        self.assistant_error = None;
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.re_enable_plugin_assistant_hooks(&plugin).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.assistant_busy = false;
                    match result {
                        Ok(view) => {
                            if page.selected.as_ref() == Some(&plugin) {
                                page.assistant_view = Some(view);
                                page.assistant_error = None;
                            }
                        }
                        Err(error) => {
                            if page.selected.as_ref() == Some(&plugin) {
                                page.assistant_error =
                                    Some(PluginPageError::from_app(&error));
                            } else {
                                logging::warn!(
                                    error.code = %error.code(),
                                    "plugin assistant hook re-enable failed"
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn assistant_replace_conflict_with_earlier(&self, plugin: &app::PluginId, cx: &App) -> bool {
        let state = self.app_state.read(cx);
        let handle = state.handle();
        let installed = state.plugins();
        let Ok(order) = handle.plugin_assistant_order() else {
            return false;
        };
        let Some(position) = order.iter().position(|other| other == plugin) else {
            return false;
        };
        order.iter().take(position).any(|other| {
            let active = installed.iter().any(|summary| {
                summary.plugin() == other
                    && summary.enabled()
                    && matches!(summary.status(), app::PluginRuntimeStatus::Active)
            });
            active
                && handle
                    .plugin_assistant_view(other)
                    .is_ok_and(|view| {
                        view.contributions().iter().any(|contribution| {
                            contribution.kind() == app::AssistantContribution::ReplaceAll
                                && contribution.authorized()
                                && contribution.enabled()
                        })
                    })
        })
    }

    fn confirm_replace_all(
        &mut self,
        plugin: app::PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(summary) = self.summary(cx, &plugin) else {
            return;
        };
        let plugin_name = summary.name().to_owned();
        let conflict = self.assistant_replace_conflict_with_earlier(&plugin, cx);
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, cx| {
            let theme = cx.global::<AppTheme>();
            let permission_row =
                crate::plugin_ui::permission_rows(&["assistant_prompt_replace".to_owned()], cx);
            let mut content = v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .children(permission_row);
            if conflict {
                content = content.child(
                    InlineAlert::new(
                        "plugin-assistant-replace-conflict",
                        t!("plugins.assistant.replace_conflict"),
                    )
                    .tone(StatusTone::Warning),
                );
            }
            let confirm_page = page.clone();
            let confirm_plugin = plugin.clone();
            let title_name = plugin_name.clone();
            AppDialog::new("plugin-assistant-replace-confirm")
                .variant(DialogVariant::Form)
                .size(DialogSize::Medium)
                .title(t!(
                    "plugins.assistant.replace_confirm.title",
                    name = title_name
                ))
                .subtitle(t!("plugins.assistant.replace_confirm.body"))
                .child(content)
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("plugins.assistant.replace_confirm.confirm")),
                )
                .on_confirm(move |_, window, cx| {
                    window.close_dialog(cx);
                    confirm_page.update(cx, |page, cx| {
                        page.set_assistant_contribution(
                            confirm_plugin.clone(),
                            app::AssistantContribution::ReplaceAll,
                            true,
                            cx,
                        );
                    });
                    false
                })
        });
    }

    fn assistant_order_rows(&self, cx: &App) -> Vec<AssistantOrderRow> {
        let handle = self.app_state.read(cx).handle();
        let installed = self.app_state.read(cx).plugins();
        self.assistant_order
            .iter()
            .filter_map(|plugin| {
                let view = handle.plugin_assistant_view(plugin).ok()?;
                if view.contributions().is_empty() {
                    return None;
                }
                let summary = installed.iter().find(|item| item.plugin() == plugin);
                let name = summary.map_or_else(
                    || SharedString::from(plugin.as_str().to_owned()),
                    |summary| SharedString::from(summary.name().to_owned()),
                );
                let meta = summary.map_or_else(
                    || SharedString::from(plugin.as_str().to_owned()),
                    plugin_ui::plugin_summary_meta,
                );
                let enabled = summary.is_none_or(|summary| summary.enabled());
                Some(AssistantOrderRow {
                    plugin: plugin.clone(),
                    name,
                    meta,
                    enabled,
                })
            })
            .collect()
    }

    fn move_assistant_plugin(
        &mut self,
        plugin: app::PluginId,
        up: bool,
        cx: &mut Context<Self>,
    ) {
        if self.assistant_order_busy {
            return;
        }
        let rows = self.assistant_order_rows(cx);
        let visible: Vec<app::PluginId> =
            rows.iter().map(|row| row.plugin.clone()).collect();
        let Some(position) = visible.iter().position(|id| id == &plugin) else {
            return;
        };
        let target = if up {
            if position == 0 {
                return;
            }
            position - 1
        } else {
            if position + 1 >= visible.len() {
                return;
            }
            position + 1
        };
        let other = visible[target].clone();
        let Some(source_index) = self.assistant_order.iter().position(|id| id == &plugin) else {
            return;
        };
        let Some(target_index) = self.assistant_order.iter().position(|id| id == &other) else {
            return;
        };
        let mut order = self.assistant_order.clone();
        order.swap(source_index, target_index);
        self.assistant_order_busy = true;
        self.assistant_error = None;
        let handle = self.app_state.read(cx).handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.set_plugin_assistant_order(order).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.assistant_order_busy = false;
                    match result {
                        Ok(()) => {
                            page.assistant_error = None;
                            page.refresh_assistant_order(cx);
                        }
                        Err(error) => {
                            page.assistant_error = Some(PluginPageError::from_app(&error));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn availability_alert(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.app_state.read(cx).plugin_availability() {
            PluginAvailability::Unavailable(_) => Some(
                InlineAlert::new(
                    "settings-plugins-unavailable",
                    t!("settings.plugins.unavailable"),
                )
                .tone(StatusTone::Info)
                .into_any_element(),
            ),
            PluginAvailability::Failed(error) => {
                let retry = action_button("settings-plugins-retry", true, cx)
                    .label(t!("shell.action.retry"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.app_state
                            .update(cx, |state, cx| state.refresh_plugins(cx));
                    }));
                let mut alert =
                    InlineAlert::new("settings-plugins-error", localize_error(error).message)
                        .tone(StatusTone::Danger)
                        .action(retry);
                if let Some(quote) = error.external_message() {
                    alert = alert.detail(quote.as_str().to_owned());
                }
                Some(alert.into_any_element())
            }
            PluginAvailability::Loading => Some(
                h_flex()
                    .items_center()
                    .gap(cx.global::<AppTheme>().style.space.control_gap)
                    .child(Spinner::new())
                    .child(t!("settings.plugins.loading"))
                    .into_any_element(),
            ),
            PluginAvailability::Ready => None,
        }
    }

    fn render_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        if let Some(alert) = self.availability_alert(cx) {
            return alert;
        }
        let mut plugins = self.app_state.read(cx).plugins().to_vec();
        plugin_ui::sort_installed_plugins(&mut plugins);
        let count = plugins.len();
        let count_label = if count == 1 {
            t!("plugins.count_one", count = count)
        } else {
            t!("plugins.count", count = count)
        };
        let open_page = action_button("settings-plugins-open", true, cx)
            .label(t!("settings.plugins.open"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(Navigate(Route::Plugins));
            }));
        let mut card = Surface::new()
            .padding(theme.style.space.panel_padding)
            .gap(theme.style.space.section_gap)
            .child(
                SectionHeader::new(t!("settings.plugins.installed")).trailing(
                    h_flex()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(
                                div(),
                                TypographyRole::Metadata,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(count_label.into_owned())),
                        )
                        .child(open_page),
                ),
            );
        if plugins.is_empty() {
            card = card.child(
                EmptyState::new(
                    "settings-plugins-empty",
                    Icon::new(concept(Concept::Plugins)),
                    t!("settings.plugins.empty"),
                )
                .variant(EmptyStateVariant::Inline),
            );
        } else {
            let count = plugins.len();
            let mut rows = v_flex().w_full();
            for (index, summary) in plugins.iter().enumerate() {
                rows = rows.child(self.render_row(summary, index + 1 < count, cx));
            }
            card = card.child(rows);
        }
        let media_tools = Surface::new()
            .padding(theme.style.space.panel_padding)
            .gap(theme.style.space.section_gap)
            .child(SectionHeader::new(t!("settings.plugins.media_tools")))
            .child(
                SettingRow::new(t!("settings.plugins.ffmpeg.title"))
                    .description(t!("settings.plugins.ffmpeg.description"))
                    .control(
                        StatusBadge::new(
                            StatusTone::Neutral,
                            t!("settings.plugins.not_available").into_owned(),
                        )
                        .id("settings-plugins-ffmpeg-status"),
                    ),
            )
            .child(
                SettingRow::new(t!("settings.plugins.local_models.title"))
                    .description(t!("settings.plugins.local_models.description"))
                    .divider(false)
                    .control(
                        StatusBadge::new(
                            StatusTone::Neutral,
                            t!("settings.plugins.not_available").into_owned(),
                        )
                        .id("settings-plugins-local-models-status"),
                    ),
            );
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(card);
        let order_rows = self.assistant_order_rows(cx);
        if !order_rows.is_empty() {
            content = content.child(self.render_assistant_order(&order_rows, cx));
        }
        if let Some(error) = self.assistant_error.clone() {
            content = content.child(error_inline_alert(
                "settings-plugins-assistant-order-error",
                &error,
            ));
        }
        content = content.child(media_tools);
        self.draw_error_alert(content, cx)
    }

    fn render_assistant_order(
        &mut self,
        rows: &[AssistantOrderRow],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let count = rows.len();
        let mut list = v_flex().w_full().min_w_0();
        for (index, row) in rows.iter().enumerate() {
            let label_up = t!(
                "settings.plugins.assistant_order.move_up",
                name = row.name.clone()
            );
            let label_down = t!(
                "settings.plugins.assistant_order.move_down",
                name = row.name.clone()
            );
            let plugin_up = row.plugin.clone();
            let plugin_down = row.plugin.clone();
            let busy = self.assistant_order_busy;
            let up = IconButton::new(
                ElementId::Name(
                    format!(
                        "settings-plugins-assistant-order-up-{}",
                        row.plugin.as_str()
                    )
                    .into(),
                ),
                Icon::new(IconName::ArrowUp),
                label_up.clone(),
            )
            .tooltip(label_up)
            .with_size(Size::Small)
            .disabled(index == 0 || busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.move_assistant_plugin(plugin_up.clone(), true, cx);
            }));
            let down = IconButton::new(
                ElementId::Name(
                    format!(
                        "settings-plugins-assistant-order-down-{}",
                        row.plugin.as_str()
                    )
                    .into(),
                ),
                Icon::new(IconName::ArrowDown),
                label_down.clone(),
            )
            .tooltip(label_down)
            .with_size(Size::Small)
            .disabled(index + 1 >= count || busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.move_assistant_plugin(plugin_down.clone(), false, cx);
            }));
            let mut controls = h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(theme.style.space.control_gap);
            if !row.enabled {
                controls = controls.child(
                    StatusBadge::new(
                        StatusTone::Neutral,
                        t!("plugins.state.disabled").into_owned(),
                    )
                    .id(ElementId::Name(
                        format!(
                            "settings-plugins-assistant-order-disabled-{}",
                            row.plugin.as_str()
                        )
                        .into(),
                    )),
                );
            }
            controls = controls.child(up).child(down);
            list = list.child(
                SettingRow::new(row.name.clone())
                    .description(row.meta.clone())
                    .divider(index + 1 < count)
                    .control(controls),
            );
        }
        div()
            .id("settings-plugins-assistant-order")
            .test_support()
            .w_full()
            .min_w_0()
            .child(
                Surface::new()
                    .padding(theme.style.space.panel_padding)
                    .gap(theme.style.space.section_gap)
                    .child(
                        SectionHeader::new(t!("settings.plugins.assistant_order.title"))
                            .description(t!("settings.plugins.assistant_order.description")),
                    )
                    .child(list),
            )
            .into_any_element()
    }

    fn draw_error_alert(&self, content: Div, cx: &mut Context<Self>) -> AnyElement {
        match self.error.clone() {
            Some(error) => v_flex()
                .w_full()
                .min_w_0()
                .gap(cx.global::<AppTheme>().style.layout.section_gap)
                .child(error_inline_alert("settings-plugins-page-error", &error))
                .child(content)
                .into_any_element(),
            None => content.into_any_element(),
        }
    }

    fn render_row(
        &mut self,
        summary: &app::InstalledPlugin,
        divider: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let plugin_id = summary.plugin().clone();
        let name = SharedString::from(summary.name().to_owned());
        let description = plugin_ui::plugin_summary_description(summary);
        let focus = self.row_focus.get(&plugin_id);
        let configure_focus = focus.map(|focus| focus.configure.clone());
        let menu_focus = focus.map(|focus| focus.menu.clone());
        let enabled = summary.enabled();
        let busy = self.busy.contains(&plugin_id);
        let switch_label = if enabled {
            t!("plugins.card.disable", name = summary.name())
        } else {
            t!("plugins.card.enable", name = summary.name())
        };
        let switch_id = ElementId::NamedChild(
            Arc::new(ElementId::NamedChild(
                Arc::new(ElementId::Name("settings-plugin-row".into())),
                plugin_id.as_str().to_owned().into(),
            )),
            "toggle".into(),
        );
        let switch_plugin = plugin_id.clone();
        let switch_view = cx.entity().downgrade();
        let switch = SwitchField::new(switch_id, enabled)
            .accessibility_label(switch_label)
            .divider(false)
            .disabled(busy)
            .on_change(move |checked, _, cx| {
                if let Some(view) = switch_view.upgrade() {
                    view.update(cx, |this, cx| {
                        this.set_enabled(switch_plugin.clone(), *checked, cx);
                    });
                }
            });
        let configure = summary.settings_page().then(|| {
            let plugin_id = plugin_id.clone();
            action_button(
                ElementId::NamedChild(
                    Arc::new(ElementId::NamedChild(
                        Arc::new(ElementId::Name("settings-plugin-row".into())),
                        plugin_id.as_str().to_owned().into(),
                    )),
                    "configure".into(),
                ),
                true,
                cx,
            )
            .label(t!("plugins.card.configure"))
            .when_some(configure_focus.clone(), |button, focus| {
                button.track_focus(&focus)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let restore = this
                    .row_focus
                    .get(&plugin_id)
                    .map(|focus| focus.configure.clone())
                    .unwrap_or_else(|| this.page_focus.clone());
                this.open_plugin(plugin_id.clone(), restore, window, cx);
            }))
        });
        let menu_label = t!("plugins.card.menu", name = summary.name());
        let menu_plugin = summary.clone();
        let app_state = self.app_state.clone();
        let restore = menu_focus
            .clone()
            .unwrap_or_else(|| self.page_focus.clone());
        let fallback = self.page_focus.clone();
        let mut menu = action_button(
            ElementId::NamedChild(
                Arc::new(ElementId::NamedChild(
                    Arc::new(ElementId::Name("settings-plugin-row".into())),
                    plugin_id.as_str().to_owned().into(),
                )),
                "menu".into(),
            ),
            true,
            cx,
        )
        .ghost()
        .icon(Icon::new(concept(Concept::More)))
        .accessibility_label(menu_label.clone())
        .tooltip(menu_label);
        if let Some(focus) = menu_focus {
            menu = menu.track_focus(&focus);
        }
        let menu = menu.dropdown_menu(move |popup, window, cx| {
            let plugin = menu_plugin.clone();
            let app_state = app_state.clone();
            let restore = restore.clone();
            let fallback = fallback.clone();
            AppMenu::new()
                .item(
                    AppMenuItem::new(t!("plugins.card.uninstall"))
                        .concept(Concept::Delete)
                        .danger()
                        .on_select(move |_, window, cx| {
                            plugin_ui::show_uninstall_confirmation(
                                plugin.clone(),
                                app_state.clone(),
                                restore.clone(),
                                fallback.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .build_in(popup, window, cx)
        });
        let mut control = h_flex()
            .items_center()
            .justify_end()
            .flex_wrap()
            .gap(theme.style.space.control_gap)
            .child(plugin_ui::plugin_state_badge(summary));
        if let Some(configure) = configure {
            control = control.child(configure);
        }
        control = control.child(switch).child(menu);
        SettingRow::new(name)
            .description(description)
            .divider(divider)
            .control(control)
            .into_any_element()
    }

    fn render_assistant_section(
        &mut self,
        summary: &app::InstalledPlugin,
        view: &app::PluginAssistantView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let plugin = summary.plugin().clone();
        let rows = assistant_contribution_rows(view.contributions());
        let busy = self.assistant_busy;
        let page = cx.weak_entity();
        let uses_hook = assistant_uses_hook(view);
        let total_rows = rows.len() + if uses_hook { 1 } else { 0 };
        let mut list = v_flex().w_full().min_w_0();
        for (index, row) in rows.iter().enumerate() {
            let label = t!(row.label_key).into_owned();
            let mut description = t!(row.description_key).into_owned();
            if !row.authorized && let Some(reason) = assistant_disabled_reason(row.kind) {
                description.push(' ');
                description.push_str(reason.as_ref());
            }
            let switch_id = ElementId::NamedChild(
                Arc::new(ElementId::NamedChild(
                    Arc::new(ElementId::Name("settings-plugin-assistant".into())),
                    plugin.as_str().to_owned().into(),
                )),
                row.kind.as_str().to_owned().into(),
            );
            let page_weak = page.clone();
            let switch_plugin = plugin.clone();
            let kind = row.kind;
            let accessibility_label = SharedString::from(format!(
                "{} {}",
                summary.name(),
                label.as_str()
            ));
            let switch = SwitchField::new(switch_id, row.enabled && row.authorized)
                .label(SharedString::from(label))
                .description(SharedString::from(description))
                .accessibility_label(accessibility_label)
                .divider(index + 1 < total_rows)
                .disabled(busy || !row.authorized)
                .on_change(move |checked, window, cx| {
                    if let Some(page) = page_weak.upgrade() {
                        page.update(cx, |page, cx| {
                            if kind == app::AssistantContribution::ReplaceAll && *checked {
                                page.confirm_replace_all(switch_plugin.clone(), window, cx);
                            } else {
                                page.set_assistant_contribution(
                                    switch_plugin.clone(),
                                    kind,
                                    *checked,
                                    cx,
                                );
                            }
                        });
                    }
                });
            list = list.child(switch);
        }
        if uses_hook {
            let (tone, status_key, description_key, reenable) =
                assistant_hook_status_copy(view.hook_status());
            let status_badge = StatusBadge::new(tone, t!(status_key).into_owned()).id(
                ElementId::Name(
                    format!(
                        "settings-plugin-assistant-hook-status-{}",
                        plugin.as_str()
                    )
                    .into(),
                ),
            );
            let mut control = h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(theme.style.space.control_gap)
                .child(status_badge);
            if reenable {
                let page_weak = page.clone();
                let reenable_plugin = plugin.clone();
                let button = action_button(
                    ElementId::Name(
                        format!(
                            "settings-plugin-assistant-reenable-{}",
                            plugin.as_str()
                        )
                        .into(),
                    ),
                    !busy,
                    cx,
                )
                .label(t!("plugins.assistant.hook.re_enable"))
                .on_click(move |_, _, cx| {
                    if let Some(page) = page_weak.upgrade() {
                        page.update(cx, |page, cx| {
                            page.re_enable_assistant_hooks(
                                reenable_plugin.clone(),
                                cx,
                            );
                        });
                    }
                });
                control = control.child(button);
            }
            list = list.child(
                SettingRow::new(t!("plugins.assistant.hook.title"))
                    .description(t!(description_key).into_owned())
                    .divider(false)
                    .control(control),
            );
        }
        let mut card = Surface::new()
            .padding(theme.style.space.panel_padding)
            .gap(theme.style.space.section_gap)
            .child(
                SectionHeader::new(t!("plugins.assistant.section"))
                    .description(t!("plugins.assistant.section_description")),
            )
            .child(list);
        if let Some(note) = assistant_replace_conflict_note(view.replace_all_conflicts()) {
            card = card.child(
                InlineAlert::new("settings-plugin-assistant-replace-conflict", note)
                    .tone(StatusTone::Warning),
            );
        }
        if let Some(error) = self.assistant_error.clone() {
            card = card.child(error_inline_alert("settings-plugin-assistant-error", &error));
        }
        div()
            .id("settings-plugin-assistant")
            .test_support()
            .w_full()
            .min_w_0()
            .child(card)
            .into_any_element()
    }

    fn render_detail(
        &mut self,
        summary: &app::InstalledPlugin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let meta = plugin_ui::plugin_summary_meta(summary);
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Icon::new(concept(Concept::Plugins))
                            .small()
                            .flex_shrink_0()
                            .text_color(theme.category(Category::Tool)),
                    )
                    .child(
                        typography(
                            div().flex_1().min_w_0().whitespace_normal(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(meta),
                    )
                    .child(plugin_ui::plugin_state_badge(summary)),
            );
        if let Some(hint) = plugin_ui::plugin_faulted_hint(summary) {
            body = body.child(
                typography(
                    div().w_full().min_w_0().whitespace_normal(),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(theme.colors.status.danger)
                .child(hint),
            );
        }
        if self.pending.is_some() {
            body = body.child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(Spinner::new())
                    .child(t!("settings.plugins.pending")),
            );
        }
        let assistant_view = self
            .assistant_view
            .clone()
            .filter(|view| !view.contributions().is_empty());
        let has_assistant_section = assistant_view.is_some();
        if let Some(view) = assistant_view.as_ref() {
            body = body.child(self.render_assistant_section(summary, view, cx));
        }
        match self.load {
            PluginPageLoad::Idle | PluginPageLoad::Loading => {
                body = body.child(
                    h_flex()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(Spinner::new())
                        .child(t!("settings.plugins.loading")),
                );
            }
            PluginPageLoad::Failed => {
                let error = self.error.clone();
                let retry = action_button("settings-plugin-retry", true, cx)
                    .label(t!("shell.action.retry"))
                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx)));
                let alert = error
                    .map(|error| error_inline_alert("settings-plugin-error", &error))
                    .unwrap_or_else(|| {
                        InlineAlert::new("settings-plugin-error", t!("settings.plugins.invalid"))
                            .tone(StatusTone::Danger)
                    });
                body = body.child(alert.action(retry));
            }
            PluginPageLoad::Ready => {
                if let Some(error) = self.error.clone() {
                    let retry = action_button("settings-plugin-retry", true, cx)
                        .label(t!("shell.action.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.reload(cx)));
                    body = body
                        .child(warning_inline_alert("settings-plugin-error", &error).action(retry));
                }
                if self.plugin_busy
                    || self
                        .snapshot
                        .as_ref()
                        .is_some_and(|view| view.busy())
                {
                    body = body.child(
                        InlineAlert::new("settings-plugin-busy", t!("plugins.settings.busy"))
                            .tone(StatusTone::Info),
                    );
                } else if let Some(view) = self.snapshot.as_ref() {
                    if let Some(tree) = view.tree() {
                        let page = cx.entity().downgrade();
                        let sink: plugin_ui::PluginUiEventSink =
                            Rc::new(move |draft, window, cx| {
                                if let Some(page) = page.upgrade() {
                                    page.update(cx, |page, cx| {
                                        page.send_draft(draft.clone(), window, cx);
                                    });
                                }
                            });
                        let resolver = |key: &str| resolved_label(view, key);
                        let tree = plugin_ui::render_ui_tree(
                            summary.plugin(),
                            tree.as_ref(),
                            self.snapshot_sequence,
                            &self.inputs,
                            !matches!(summary.status(), app::PluginRuntimeStatus::Faulted { .. }),
                            window,
                            cx,
                            &resolver,
                            sink,
                        );
                        body = body.child(
                            Surface::new()
                                .padding(theme.style.space.panel_padding)
                                .child(tree),
                        );
                    } else if !summary.settings_page() && !has_assistant_section {
                        body = body.child(
                            InlineAlert::new(
                                "settings-plugin-no-page",
                                t!("settings.plugins.no_page"),
                            )
                            .tone(StatusTone::Info),
                        );
                    }
                } else if !summary.settings_page() && !has_assistant_section {
                    body = body.child(
                        InlineAlert::new("settings-plugin-no-page", t!("settings.plugins.no_page"))
                            .tone(StatusTone::Info),
                    );
                }
            }
        }
        body.into_any_element()
    }
}

fn error_inline_alert(id: &'static str, error: &PluginPageError) -> InlineAlert {
    let mut alert = InlineAlert::new(id, error.message.clone()).tone(StatusTone::Danger);
    if let Some(detail) = error.detail.clone() {
        alert = alert.detail(detail);
    }
    alert
}

fn warning_inline_alert(id: &'static str, error: &PluginPageError) -> InlineAlert {
    error_inline_alert(id, error).tone(StatusTone::Warning)
}

fn resolved_label(view: &app::PluginSettingsView, key: &str) -> Option<SharedString> {
    view.text(key)
        .map(|text| SharedString::from(text.to_owned()))
        .or_else(|| {
            (key.contains(' ') || key.chars().next().is_some_and(char::is_uppercase))
                .then(|| SharedString::from(key.to_owned()))
        })
}

impl EventEmitter<Navigate> for PluginsSettingsPage {}

impl Render for PluginsSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let content = match self.selected.clone() {
            Some(selected) => match self.summary(cx, &selected) {
                Some(summary) => self.render_detail(&summary, window, cx),
                None => self.render_list(cx),
            },
            None => self.render_list(cx),
        };
        div()
            .w_full()
            .min_w_0()
            .track_focus(&self.page_focus)
            .tab_stop(true)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.layout.section_gap)
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use app::{AssistantContribution, ContributionState};

    use super::{
        assistant_contribution_copy, assistant_contribution_rows,
        assistant_contribution_uses_hook, assistant_disabled_reason,
        assistant_replace_conflict_note,
    };
    use crate::i18n::{LocalePreference, scope_locale};

    #[test]
    fn assistant_rows_include_only_declared_contributions_with_permissions() {
        let rows = assistant_contribution_rows(&[
            ContributionState::new(AssistantContribution::Sections, false, false),
            ContributionState::new(AssistantContribution::Skills, true, true),
            ContributionState::new(AssistantContribution::ReplaceAll, false, false),
            ContributionState::new(AssistantContribution::Tools, true, false),
        ]);
        assert_eq!(
            rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![
                AssistantContribution::Sections,
                AssistantContribution::Skills,
                AssistantContribution::ReplaceAll,
                AssistantContribution::Tools,
            ]
        );
        assert!(!rows[0].authorized);
        assert!(!rows[0].enabled);
        assert_eq!(rows[0].disabled_permission, Some("assistant_prompt"));
        assert!(rows[1].authorized);
        assert!(rows[1].enabled);
        assert_eq!(rows[1].disabled_permission, None);
        assert_eq!(
            rows[2].disabled_permission,
            Some("assistant_prompt_replace")
        );
        assert_eq!(rows[3].disabled_permission, None);
    }

    #[test]
    fn unauthorized_contribution_reason_uses_install_permission_copy() {
        {
            let _locale = scope_locale(LocalePreference::En, None);
            let reason =
                assistant_disabled_reason(AssistantContribution::ReplaceAll).expect("reason");
            assert_eq!(
                reason.as_ref(),
                "Permission not granted: Can replace the assistant's entire system prompt (you must approve it or turn it on in settings)"
            );
        }
        {
            let _locale = scope_locale(LocalePreference::ZhCn, None);
            let reason =
                assistant_disabled_reason(AssistantContribution::BeforeTurn).expect("reason");
            assert_eq!(reason.as_ref(), "未授予权限：可读取并修改你发给助手的消息");
        }
    }

    #[test]
    fn conflict_note_only_appears_for_conflicting_replace_all() {
        let _locale = scope_locale(LocalePreference::En, None);
        assert!(assistant_replace_conflict_note(false).is_none());
        assert_eq!(
            assistant_replace_conflict_note(true)
                .expect("conflict note")
                .as_ref(),
            "Another plugin earlier in the Assistant extension order also replaces the system prompt. Only the first enabled one takes effect."
        );
    }

    #[test]
    fn every_assistant_contribution_has_display_copy() {
        for kind in [
            AssistantContribution::Skills,
            AssistantContribution::Teams,
            AssistantContribution::Sections,
            AssistantContribution::ReplaceAll,
            AssistantContribution::Tools,
            AssistantContribution::Commands,
            AssistantContribution::BeforeTurn,
            AssistantContribution::AfterAssistant,
            AssistantContribution::Request,
            AssistantContribution::StreamGate,
            AssistantContribution::ToolResults,
            AssistantContribution::Surfaces,
        ] {
            assert!(assistant_contribution_copy(kind).is_some());
        }
    }

    #[test]
    fn every_assistant_contribution_reports_whether_it_uses_hooks() {
        for kind in [
            AssistantContribution::Sections,
            AssistantContribution::ReplaceAll,
            AssistantContribution::BeforeTurn,
            AssistantContribution::AfterAssistant,
            AssistantContribution::Request,
            AssistantContribution::StreamGate,
            AssistantContribution::ToolResults,
        ] {
            assert!(assistant_contribution_uses_hook(kind), "{kind:?}");
        }
        for kind in [
            AssistantContribution::Skills,
            AssistantContribution::Teams,
            AssistantContribution::Tools,
            AssistantContribution::Commands,
            AssistantContribution::Surfaces,
        ] {
            assert!(!assistant_contribution_uses_hook(kind), "{kind:?}");
        }
    }

    #[test]
    fn v15_assistant_contributions_require_their_permissions() {
        for (kind, permission) in [
            (AssistantContribution::Request, "assistant_step"),
            (AssistantContribution::StreamGate, "assistant_stream"),
            (AssistantContribution::ToolResults, "assistant_tool_results"),
            (AssistantContribution::Surfaces, "assistant_surface"),
        ] {
            let copy = assistant_contribution_copy(kind).expect("copy");
            assert_eq!(copy.permission, Some(permission));
        }
    }
}
