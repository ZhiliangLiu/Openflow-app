use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Category, MotionTokens, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::viewer::MediaViewer;
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, EmptyState, EmptyStateVariant, InlineAlert, PageScaffold, PageWidth,
    SectionHeader, StatusBadge, StatusTone, Surface, SwitchField, action_button, typography,
};
use crate::home::projects::RevealBatch;
use crate::i18n::{LocalizedError, localize_error};
use crate::plugin_ui;
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::app_state::PluginAvailability;
use crate::state::{AppState, AppStateEvent, ErrorCenter};

const PLUGIN_AUTHORING_GUIDE: &str =
    "https://github.com/OpenflowAI/Openflow/blob/master/docs/plugins/authoring.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPluginSettings(pub app::PluginId);

struct PluginCardFocus {
    configure: FocusHandle,
    menu: FocusHandle,
}

#[derive(Default)]
struct MeasuredWidth(Option<Pixels>);

pub struct PluginsView {
    app_state: Entity<AppState>,
    region: FocusHandle,
    install_focus: FocusHandle,
    empty_install_focus: FocusHandle,
    card_focus: HashMap<app::PluginId, PluginCardFocus>,
    reveal: RevealBatch,
    installing: bool,
    snapshot_install_path: Option<PathBuf>,
    busy: HashSet<app::PluginId>,
    legacy: Vec<app::LegacyPluginEntry>,
    error: Option<LocalizedError>,
    _subscriptions: Vec<Subscription>,
}

impl PluginsView {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let region = cx.focus_handle();
        let install_focus = cx.focus_handle().tab_stop(true);
        let empty_install_focus = cx.focus_handle().tab_stop(true);
        let mut reveal = RevealBatch::default();
        reveal.start([ElementId::from("plugins-installed")], cx);
        let mut view = Self {
            app_state: app_state.clone(),
            region,
            install_focus,
            empty_install_focus,
            card_focus: HashMap::new(),
            reveal,
            installing: false,
            snapshot_install_path: None,
            busy: HashSet::new(),
            legacy: Vec::new(),
            error: None,
            _subscriptions: Vec::new(),
        };
        view.sync_card_focus(cx);
        view._subscriptions.push(
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::PluginsChanged | AppStateEvent::SnapshotReplaced => {
                        this.sync_card_focus(cx);
                        let plugin_ids = this
                            .app_state
                            .read(cx)
                            .plugins()
                            .iter()
                            .map(|plugin| plugin.plugin().clone())
                            .collect::<Vec<_>>();
                        this.busy
                            .retain(|id| plugin_ids.iter().any(|plugin| plugin == id));
                        cx.notify();
                    }
                    AppStateEvent::PluginSettingsChanged { .. }
                    | AppStateEvent::PluginActivityChanged { .. }
                    | AppStateEvent::PluginNodeStatusChanged { .. }
                    | AppStateEvent::ProjectChanged
                    | AppStateEvent::ProjectsListChanged
                    | AppStateEvent::DocumentChanged
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::PendingInteractionsUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::SettingsChanged
                    | AppStateEvent::UpdateChanged
                    | AppStateEvent::RepositoryChanged
                    | AppStateEvent::TrashChanged
                    | AppStateEvent::SessionOpenRequested
                    | AppStateEvent::OpenGenerationNode => {}
                },
            ),
        );
        let handle = app_state.read(cx).handle().clone();
        cx.spawn(
            async move |this, cx| match handle.legacy_plugin_inventory().await {
                Ok(entries) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.legacy = entries;
                            cx.notify();
                        });
                    }
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "home plugins legacy inventory unavailable"
                    );
                }
            },
        )
        .detach();
        view
    }

    pub(crate) fn skip_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal.cancel();
        cx.notify();
    }

    fn sync_card_focus(&mut self, cx: &App) {
        let plugin_ids = self
            .app_state
            .read(cx)
            .plugins()
            .iter()
            .map(|plugin| plugin.plugin().clone())
            .collect::<Vec<_>>();
        self.card_focus
            .retain(|plugin, _| plugin_ids.iter().any(|id| id == plugin));
        for plugin in plugin_ids {
            self.card_focus
                .entry(plugin)
                .or_insert_with(|| PluginCardFocus {
                    configure: cx.focus_handle(),
                    menu: cx.focus_handle(),
                });
        }
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        self.error = None;
        cx.notify();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("plugins.install").into_owned().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await;
            if let Some(this) = this.upgrade() {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            if let Err(error) = this.update_in(cx, |view, window, cx| {
                                view.inspect_path(path, window, cx);
                            }) {
                                logging::warn!(reason = ?error, "plugin inspect window unavailable");
                            }
                        } else {
                            this.update(cx, |view, cx| {
                                view.installing = false;
                                cx.notify();
                            });
                        }
                    }
                    Ok(Ok(None)) => {
                        this.update(cx, |view, cx| {
                            view.installing = false;
                            cx.notify();
                        });
                    }
                    Ok(Err(_)) | Err(_) => {
                        if let Err(error) = this.update_in(cx, |view, window, cx| {
                            view.installing = false;
                            Toast::error(t!("plugins.install.picker_failed").into_owned())
                                .push(window, cx);
                            cx.notify();
                        }) {
                            logging::warn!(reason = ?error, "plugin picker toast window unavailable");
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn inspect_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let source_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let locale = rust_i18n::locale().to_string();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .inspect_plugin_package(path, locale, app::CancellationToken::new())
                .await;
            while result.is_ok()
                && this.upgrade().is_some()
                && cx.update(MediaViewer::modal_active).unwrap_or(false)
            {
                cx.background_executor()
                    .timer(MotionTokens::default().slow)
                    .await;
            }
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |view, window, cx| {
                    view.installing = false;
                    match result {
                        Ok(inspection) => {
                            view.error = None;
                            plugin_ui::show_install_confirmation(
                                inspection,
                                source_name,
                                view.app_state.clone(),
                                view.install_focus.clone(),
                                view.region.clone(),
                                window,
                                cx,
                            );
                        }
                        Err(error) => {
                            view.error = Some(localize_error(&error));
                        }
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "plugin inspect result window unavailable");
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
                self.error = Some(localize_error(&error));
                cx.notify();
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let request = app::PluginEnableRequest::new(plugin.clone(), generation, enabled);
            let result = handle.set_plugin_enabled(request).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    view.busy.remove(&plugin);
                    if let Err(error) = result {
                        view.error = Some(localize_error(&error));
                    } else {
                        view.error = None;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn set_snapshot_install_path(&mut self, path: PathBuf) {
        self.snapshot_install_path = Some(path);
    }

    pub fn snapshot_open_install(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(path) = self.snapshot_install_path.take() else {
            return Err("plugin package path unavailable".to_owned());
        };
        self.snapshot_open_install_from(path, window, cx)
    }

    pub fn snapshot_open_install_from(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !matches!(
            self.app_state.read(cx).plugin_availability(),
            PluginAvailability::Ready
        ) {
            return Err("plugin support is unavailable".to_owned());
        }
        self.inspect_path(path, window, cx);
        Ok(())
    }

    pub fn snapshot_open_uninstall(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plugin = self
            .app_state
            .read(cx)
            .plugins()
            .first()
            .cloned()
            .ok_or_else(|| "no installed plugin for the snapshot".to_owned())?;
        let focus = self.redirect_focus(plugin.plugin());
        plugin_ui::show_uninstall_confirmation(
            plugin,
            self.app_state.clone(),
            focus,
            self.region.clone(),
            window,
            cx,
        );
        Ok(())
    }

    pub fn snapshot_open_delete_data(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plugin = self
            .app_state
            .read(cx)
            .plugins()
            .first()
            .cloned()
            .ok_or_else(|| "no installed plugin for the snapshot".to_owned())?;
        let focus = self.focus_for_menu(plugin.plugin());
        plugin_ui::show_delete_data_confirmation(
            plugin,
            self.app_state.clone(),
            focus,
            self.region.clone(),
            window,
            cx,
        );
        Ok(())
    }

    fn redirect_focus(&self, plugin: &app::PluginId) -> FocusHandle {
        self.card_focus
            .get(plugin)
            .map(|focus| focus.menu.clone())
            .unwrap_or_else(|| self.region.clone())
    }

    fn focus_for_menu(&self, plugin: &app::PluginId) -> FocusHandle {
        self.card_focus
            .get(plugin)
            .map(|focus| focus.menu.clone())
            .unwrap_or_else(|| self.region.clone())
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let availability = self.app_state.read(cx).plugin_availability().clone();
        if matches!(&availability, PluginAvailability::Unavailable(_)) {
            return h_flex().into_any_element();
        }
        let available = !matches!(&availability, PluginAvailability::Loading);
        let install = action_button("plugins-install", available, cx)
            .primary()
            .icon(Icon::new(concept(Concept::Add)))
            .label(if self.installing {
                t!("plugins.install.running")
            } else {
                t!("plugins.install")
            })
            .loading(self.installing)
            .track_focus(&self.install_focus)
            .on_click(cx.listener(|this, _, window, cx| this.install(window, cx)));
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(cx.global::<AppTheme>().style.space.control_gap)
            .child(install)
            .into_any_element()
    }

    fn render_unavailable(&mut self, error: &app::AppError, cx: &mut Context<Self>) -> AnyElement {
        let reading_width = cx.global::<AppTheme>().style.layout.reading_width;
        let connectors = action_button("plugins-connectors", true, cx)
            .icon(Icon::new(concept(Concept::Connector)))
            .label(t!("plugins.connectors"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(Navigate(Route::Settings(SettingsSection::Connectors)));
            }));
        div()
            .w_full()
            .max_w(reading_width)
            .child(
                InlineAlert::new("plugins-unavailable", t!("plugins.unavailable"))
                    .tone(StatusTone::Info)
                    .detail(localize_error(error).message)
                    .action(connectors),
            )
            .into_any_element()
    }

    fn render_failure(&mut self, error: &app::AppError, cx: &mut Context<Self>) -> AnyElement {
        let retry = action_button("plugins-retry", true, cx)
            .label(t!("shell.action.retry"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.app_state
                    .update(cx, |state, cx| state.refresh_plugins(cx));
            }));
        let mut alert = InlineAlert::new("plugins-error", localize_error(error).message)
            .tone(StatusTone::Danger)
            .action(retry);
        if let Some(quote) = error.external_message() {
            alert = alert.detail(quote.as_str().to_owned());
        }
        alert.into_any_element()
    }

    fn render_card(
        &mut self,
        plugin: &app::InstalledPlugin,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let plugin_id = plugin.plugin().clone();
        let name = SharedString::from(plugin.name().to_owned());
        let meta = plugin_ui::plugin_summary_meta(plugin);
        let focus = self.card_focus.get(&plugin_id);
        let configure_focus = focus.map(|focus| focus.configure.clone());
        let menu_focus = focus.map(|focus| focus.menu.clone());
        let enabled = plugin.enabled();
        let busy = self.busy.contains(&plugin_id);
        let switch_label = if enabled {
            t!("plugins.card.disable", name = plugin.name())
        } else {
            t!("plugins.card.enable", name = plugin.name())
        };
        let switch_id = ElementId::NamedChild(
            Arc::new(ElementId::NamedChild(
                Arc::new(ElementId::Name("plugin-row".into())),
                plugin.plugin().as_str().to_owned().into(),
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
        let configure = plugin.settings_page().then(|| {
            let plugin_id = plugin_id.clone();
            action_button(
                ElementId::NamedChild(
                    Arc::new(ElementId::NamedChild(
                        Arc::new(ElementId::Name("plugin-row".into())),
                        plugin.plugin().as_str().to_owned().into(),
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
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(OpenPluginSettings(plugin_id.clone()));
            }))
        });
        let menu_label = t!("plugins.card.menu", name = plugin.name());
        let menu_id = ElementId::NamedChild(
            Arc::new(ElementId::NamedChild(
                Arc::new(ElementId::Name("plugin-row".into())),
                plugin.plugin().as_str().to_owned().into(),
            )),
            "menu".into(),
        );
        let menu_plugin = plugin.clone();
        let menu_app_state = self.app_state.clone();
        let menu_restore = menu_focus.clone().unwrap_or_else(|| self.region.clone());
        let menu_fallback = self.region.clone();
        let mut menu = action_button(menu_id, true, cx)
            .ghost()
            .icon(Icon::new(concept(Concept::More)))
            .accessibility_label(menu_label.clone())
            .tooltip(menu_label);
        if let Some(focus) = menu_focus {
            menu = menu.track_focus(&focus);
        }
        let menu = menu.dropdown_menu(move |popup, window, cx| {
            let plugin = menu_plugin.clone();
            let app_state = menu_app_state.clone();
            let restore = menu_restore.clone();
            let fallback = menu_fallback.clone();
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
        let trailing_actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(switch)
            .child(menu);
        let mut actions = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(theme.style.space.control_gap);
        if let Some(configure) = configure {
            actions = actions.child(configure);
        }
        actions = actions
            .child(div().flex_1().min_w_0())
            .child(trailing_actions);
        let name_id = ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-name".into())),
            plugin_id.as_str().to_owned().into(),
        );
        let meta_id = ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-meta".into())),
            plugin_id.as_str().to_owned().into(),
        );
        let mut card = Surface::new()
            .padding(theme.style.space.panel_padding)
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
                        div()
                            .id(name_id)
                            .flex_1()
                            .min_w_0()
                            .tooltip({
                                let name = name.clone();
                                move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                            })
                            .child(
                                typography(
                                    div().w_full().min_w_0().truncate(),
                                    TypographyRole::Body,
                                    theme.style.default_size,
                                    cx,
                                )
                                .child(name),
                            ),
                    )
                    .child(plugin_ui::plugin_state_badge(plugin)),
            )
            .child(
                div()
                    .id(meta_id)
                    .w_full()
                    .min_w_0()
                    .tooltip({
                        let meta = meta.clone();
                        move |window, cx| Tooltip::new(meta.clone()).build(window, cx)
                    })
                    .child(
                        typography(
                            div().w_full().min_w_0().truncate(),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(meta),
                    ),
            );
        if let Some(hint) = plugin_ui::plugin_faulted_hint(plugin) {
            card = card.child(
                typography(
                    div().w_full().min_w_0().whitespace_normal(),
                    TypographyRole::Caption,
                    theme.style.default_size,
                    cx,
                )
                .text_color(theme.colors.status.danger)
                .child(hint),
            );
        }
        card.child(actions).into_any_element()
    }

    fn render_legacy(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.legacy.is_empty() {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let now = crate::snapshot::snapshot_now_millis();
        let rows = self
            .legacy
            .iter()
            .map(|entry| {
                let (type_key, type_label) = match entry.plugin_type() {
                    app::LegacyPluginType::Node => ("node", t!("plugins.legacy.type.node")),
                    app::LegacyPluginType::Tool => ("tool", t!("plugins.legacy.type.tool")),
                    app::LegacyPluginType::Extension => {
                        ("extension", t!("plugins.legacy.type.extension"))
                    }
                    _ => ("unsupported", t!("plugins.state.unsupported")),
                };
                let installed = entry.installed_at_ms().map(|timestamp| {
                    t!(
                        "plugins.legacy.installed",
                        date = crate::format::date(timestamp, now)
                    )
                    .into_owned()
                });
                let name = SharedString::from(entry.name().to_owned());
                let entry_key = SharedString::from(format!("{type_key}:{}", entry.name()));
                let name_id = ElementId::NamedChild(
                    Arc::new(ElementId::Name("plugins-legacy-name".into())),
                    entry_key.clone(),
                );
                let badge_id = ElementId::NamedChild(
                    Arc::new(ElementId::Name("plugins-legacy-type".into())),
                    entry_key.clone(),
                );
                let guide_id = ElementId::NamedChild(
                    Arc::new(ElementId::Name("plugins-legacy-guide".into())),
                    entry_key,
                );
                let handle = self.app_state.read(cx).handle().clone();
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        div()
                            .id(name_id)
                            .flex_1()
                            .min_w_0()
                            .tooltip({
                                let name = name.clone();
                                move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                            })
                            .child(
                                typography(
                                    div().w_full().min_w_0().truncate(),
                                    TypographyRole::Body,
                                    theme.style.default_size,
                                    cx,
                                )
                                .child(name),
                            ),
                    )
                    .child(
                        StatusBadge::new(StatusTone::Warning, type_label.into_owned()).id(badge_id),
                    )
                    .when_some(installed, |row, installed| {
                        row.child(
                            typography(
                                div(),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(installed),
                        )
                    })
                    .child(
                        action_button(guide_id, true, cx)
                            .ghost()
                            .label(t!("plugins.legacy.guide"))
                            .on_click(move |_, _, cx| {
                                let handle = handle.clone();
                                cx.spawn(async move |cx| {
                                    if let Err(error) =
                                        handle.open_url(PLUGIN_AUTHORING_GUIDE).await
                                    {
                                        cx.update(|cx| {
                                            ErrorCenter::report(
                                                "plugins.authoring_guide",
                                                error,
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .detach();
                            }),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        Some(
            Surface::new()
                .padding(theme.style.space.panel_padding)
                .gap(theme.style.space.section_gap)
                .child(SectionHeader::new(t!("plugins.legacy.title")))
                .child(InlineAlert::new(
                    "plugins-legacy-description",
                    t!("plugins.legacy.description"),
                ))
                .children(rows)
                .into_any_element(),
        )
    }

    fn measured_grid(
        &mut self,
        id: &'static str,
        cards: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let gutter = theme.style.layout.grid_gutter;
        let measured =
            window.use_keyed_state(ElementId::Name(id.into()), cx, |_, _| MeasuredWidth(None));
        let available = measured.read(cx).0;
        let columns = available
            .map(|width| {
                let width = f32::from(width);
                let gutter = f32::from(gutter);
                (((width + gutter) / (280.0 + gutter)).floor() as u16).clamp(1, 4)
            })
            .unwrap_or(1);
        let probe = {
            let measured = measured.clone();
            container_query(move |size, window, cx| {
                if measured.read(cx).0 != Some(size.width) {
                    let width = size.width;
                    window.defer(cx, move |_, cx| {
                        measured.update(cx, |measured, cx| {
                            if measured.0 != Some(width) {
                                measured.0 = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
        };
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .grid()
                    .grid_cols(columns)
                    .gap(gutter)
                    .children(cards),
            )
            .child(probe)
            .into_any_element()
    }
}

impl EventEmitter<Navigate> for PluginsView {}
impl EventEmitter<OpenPluginSettings> for PluginsView {}

impl Render for PluginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let availability = self.app_state.read(cx).plugin_availability().clone();
        let mut plugins = self.app_state.read(cx).plugins().to_vec();
        let count = plugins.len();
        let count_label = if count == 1 {
            t!("plugins.count_one", count = count).into_owned()
        } else {
            t!("plugins.count", count = count).into_owned()
        };
        let header = self.render_header(cx);
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap);
        match &availability {
            PluginAvailability::Loading => {
                body = body.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(Spinner::new())
                        .child(t!("plugins.loading")),
                );
            }
            PluginAvailability::Unavailable(error) => {
                body = body.child(self.render_unavailable(error, cx));
            }
            PluginAvailability::Failed(error) => {
                body = body.child(self.render_failure(error, cx));
            }
            PluginAvailability::Ready => {
                if let Some(error) = self.error.clone() {
                    body = body.child(
                        InlineAlert::new("plugins-page-error", error.message)
                            .tone(StatusTone::Danger)
                            .when_some(error.external_quote, |alert, quote| alert.detail(quote)),
                    );
                }
                if plugins.is_empty() {
                    let install = action_button("plugins-empty-install", true, cx)
                        .icon(Icon::new(concept(Concept::Add)))
                        .label(t!("plugins.install"))
                        .track_focus(&self.empty_install_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.install(window, cx)));
                    body = body.child(
                        EmptyState::new(
                            "plugins-empty",
                            Icon::new(concept(Concept::Plugins)),
                            t!("plugins.empty.title"),
                        )
                        .variant(EmptyStateVariant::Page)
                        .description(t!("plugins.empty.description"))
                        .action(install),
                    );
                } else {
                    plugin_ui::sort_installed_plugins(&mut plugins);
                    let cards = plugins
                        .iter()
                        .map(|plugin| self.render_card(plugin, window, cx))
                        .collect::<Vec<_>>();
                    body = body.child(self.measured_grid("plugins-grid", cards, window, cx));
                }
                if let Some(legacy) = self.render_legacy(cx) {
                    body = body.child(legacy);
                }
            }
        }
        let content = self.reveal.item(
            &ElementId::from("plugins-installed"),
            body.into_any_element(),
            window,
            cx,
        );
        div()
            .id("plugins-region")
            .size_full()
            .track_focus(&self.region)
            .focusable()
            .child(
                PageScaffold::new("plugins-page")
                    .width(PageWidth::Wide)
                    .title(t!("plugins.title"))
                    .count(count_label)
                    .actions(header)
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
    use theme::{ThemePreference, ThemeRegistry};

    use super::PluginsView;
    use crate::state::AppState;

    fn install_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    fn start_app() -> (tokio::runtime::Runtime, TestAppHarness) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        (runtime, harness)
    }

    fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
        for _ in 0..rounds {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
    }

    #[gpui_kit::test]
    fn installed_plugins_sort_by_display_name_then_id(cx: &mut TestAppContext) {
        install_theme(cx);
        let (runtime, harness) = start_app();
        runtime
            .block_on(harness.install_plugin_fixture("example.preferences"))
            .expect("installed fixture");
        runtime
            .block_on(harness.install_plugin_fixture("example.captions"))
            .expect("installed fixture");
        let handle = harness.handle();
        let mut plugins = handle
            .plugin_inventory()
            .expect("plugin inventory")
            .plugins()
            .to_vec();
        crate::plugin_ui::sort_installed_plugins(&mut plugins);
        let names = plugins
            .iter()
            .map(|plugin| plugin.name().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "Example Captions".to_owned(),
                "Example Preferences".to_owned()
            ]
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn toggle_request_uses_the_inventory_generation(cx: &mut TestAppContext) {
        install_theme(cx);
        let (runtime, harness) = start_app();
        runtime
            .block_on(harness.install_plugin_fixture("example.preferences"))
            .expect("installed fixture");
        let handle = harness.handle();
        let inventory = handle.plugin_inventory().expect("plugin inventory");
        let plugin = inventory
            .plugins()
            .first()
            .cloned()
            .expect("installed plugin");
        assert_ne!(inventory.generation(), plugin.generation());
        let mut view_slot = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let view = cx.new(|cx| PluginsView::new(app_state, window, cx));
            view_slot = Some(view.clone());
            Root::new(view, window, cx)
        });
        let mut window = window.clone();
        let view = view_slot.expect("plugins view");
        pump(&runtime, &mut window, 2);
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.set_enabled(plugin.plugin().clone(), false, cx);
            });
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            window.run_until_parked();
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
            let inventory = handle.plugin_inventory().expect("plugin inventory");
            let current = inventory
                .plugins()
                .iter()
                .find(|installed| installed.plugin() == plugin.plugin())
                .expect("installed plugin");
            if !current.enabled() {
                break;
            }
            assert!(Instant::now() < deadline, "plugin was not disabled");
        }
        let error = window.update(|_, cx| view.read(cx).error.clone());
        assert!(error.is_none(), "toggle error: {error:?}");
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
