use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{AnyWindowHandle, AppContext as _, *};
use rust_i18n::t;
use theme::{AppTheme, Category, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{
    AppMenu, AppMenuItem, EmptyState, EmptyStateVariant, InlineAlert, SectionHeader, SettingRow,
    StatusBadge, StatusTone, Surface, SwitchField, action_button, typography,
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
            page_focus,
            restore_focus: None,
            window_handle: Some(window.window_handle()),
            _subscriptions: Vec::new(),
        };
        page.sync_row_focus(cx);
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
                        cx.notify();
                    }
                    AppStateEvent::PluginSettingsChanged { plugin } => {
                        if this.selected.as_ref() == Some(plugin) && this.pending.is_none() {
                            this.reload(cx);
                        }
                    }
                    AppStateEvent::PluginActivityChanged { plugin } => {
                        if this.selected.as_ref() == Some(plugin) {
                            this.reload(cx);
                        }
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
        self.load = PluginPageLoad::Loading;
        self.clear_inputs();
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
        let content = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(card)
            .child(media_tools);
        self.draw_error_alert(content, cx)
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
                    } else if !summary.settings_page() {
                        body = body.child(
                            InlineAlert::new(
                                "settings-plugin-no-page",
                                t!("settings.plugins.no_page"),
                            )
                            .tone(StatusTone::Info),
                        );
                    }
                } else if !summary.settings_page() {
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
