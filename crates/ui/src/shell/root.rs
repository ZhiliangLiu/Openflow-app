use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Size as ControlSize;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::label::Label;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::sidebar::{Sidebar, SidebarGroup, SidebarItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Collapsible, Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, ResolvedMode, TypographyRole};

use crate::design::{
    action_button, alert_dialog_style, clickable, dialog_width, icon_button, notification_style,
    typography,
};
use crate::home::assets::AssetLibraryView;
use crate::home::home::{HomeView, TrumanMapHomeView};
use crate::home::plugins::PluginsView;
use crate::home::projects::ProjectsView;
use crate::home::welcome::WelcomeView;
use crate::settings::shell_and_general::SettingsShell;
use crate::shell::command_palette::{CommandPalette, PaletteAction, PaletteMode};
use crate::shell::menu_and_window::{
    MinimizeWindow, NewProject, OpenCommandPalette, OpenGithub, OpenProject, OpenSettings,
    QuickOpen, ZoomWindow,
};
use crate::snapshot::SnapshotOverlay;
use crate::state::{
    AppState, AppStateEvent, ErrorCenter, ErrorRecoveryAction, ErrorSurfaced, UiPreferences,
    WindowGeometryState,
};
use crate::workspace::workspace::WorkspaceShell;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    TextModels,
    MediaModels,
    Appearance,
    Personalization,
    Connectors,
    Plugins,
    Developer,
    Logs,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 10] = [
        SettingsSection::General,
        SettingsSection::TextModels,
        SettingsSection::MediaModels,
        SettingsSection::Appearance,
        SettingsSection::Personalization,
        SettingsSection::Connectors,
        SettingsSection::Plugins,
        SettingsSection::Developer,
        SettingsSection::Logs,
        SettingsSection::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "settings.section.general",
            SettingsSection::TextModels => "settings.section.text_models",
            SettingsSection::MediaModels => "settings.section.media_models",
            SettingsSection::Appearance => "settings.section.appearance",
            SettingsSection::Personalization => "settings.section.personalization",
            SettingsSection::Connectors => "settings.section.connectors",
            SettingsSection::Plugins => "settings.section.plugins",
            SettingsSection::Developer => "settings.section.developer",
            SettingsSection::Logs => "settings.section.logs",
            SettingsSection::About => "settings.section.about",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            SettingsSection::General => IconName::Settings2,
            SettingsSection::TextModels => IconName::Bot,
            SettingsSection::MediaModels => IconName::Images,
            SettingsSection::Appearance => IconName::Palette,
            SettingsSection::Personalization => IconName::UserPen,
            SettingsSection::Connectors => IconName::Plug,
            SettingsSection::Plugins => IconName::Puzzle,
            SettingsSection::Developer => IconName::SquareTerminal,
            SettingsSection::Logs => IconName::Logs,
            SettingsSection::About => IconName::Info,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Projects,
    Assets,
    Plugins,
    TrumanMap,
    Welcome,
    Workspace,
    Settings(SettingsSection),
}

impl Route {
    pub fn shows_home_sidebar(self) -> bool {
        match self {
            Route::Home
            | Route::Projects
            | Route::Assets
            | Route::Plugins
            | Route::TrumanMap
            | Route::Welcome => true,
            Route::Workspace | Route::Settings(_) => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Navigate(pub Route);

#[derive(Clone, Copy, Debug)]
pub struct NavigateBack;

const NARROW_WINDOW_WIDTH: f32 = 900.0;

pub fn resolved_mode(appearance: WindowAppearance) -> ResolvedMode {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ResolvedMode::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ResolvedMode::Dark,
    }
}

pub fn previous_route_after(current: Route, previous: Route) -> Route {
    match current {
        Route::Settings(_) => previous,
        Route::Home
        | Route::Projects
        | Route::Assets
        | Route::Plugins
        | Route::TrumanMap
        | Route::Welcome
        | Route::Workspace => current,
    }
}

pub fn back_target(previous: Route, has_project: bool) -> Route {
    match previous {
        Route::Settings(_) => Route::Home,
        Route::Workspace if !has_project => Route::Home,
        route => route,
    }
}

pub fn control_size(cx: &App) -> gpui_kit::component::Size {
    cx.try_global::<theme::AppTheme>()
        .map(|theme| theme.style.default_size)
        .unwrap_or(ControlSize::Small)
}

pub fn brand_header(collapsed: bool, window: &Window, cx: &App) -> impl IntoElement {
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(crate::assets::logo_mark(24.0, window, cx))
        .when(!collapsed, |header| {
            header.child(
                Label::new("Openflow")
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
        })
}

#[derive(Clone)]
struct RecentProjectItem {
    name: SharedString,
    directory: PathBuf,
    color: Hsla,
    shell: WeakEntity<AppShell>,
    collapsed: bool,
}

impl Collapsible for RecentProjectItem {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
}

impl SidebarItem for RecentProjectItem {
    fn render(
        self,
        id: impl Into<ElementId>,
        _window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let label = self.name.clone();
        let shell = self.shell.clone();
        let directory = self.directory.clone();
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        clickable(
            typography(
                h_flex()
                    .id(id)
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .overflow_x_hidden()
                    .gap_x_2()
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(theme.style.radius.md)
                    .text_color(colors.text.secondary)
                    .role(Role::TreeItem)
                    .aria_label(self.name.clone()),
                TypographyRole::Navigation,
                theme.style.default_size,
                cx,
            ),
            true,
        )
        .hover(|row| row.bg(colors.state.hover).text_color(colors.text.primary))
        .active(|row| row.bg(colors.state.pressed).text_color(colors.text.primary))
        .when(self.collapsed, |row| row.justify_center())
        .child(
            div()
                .flex_shrink_0()
                .size(px(6.0))
                .rounded_full()
                .bg(self.color),
        )
        .when(!self.collapsed, |row| {
            row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
        })
        .on_click(move |_, _, cx| {
            let Some(shell) = shell.upgrade() else {
                logging::warn!("recent project item clicked after shell released");
                return;
            };
            shell.update(cx, |shell, cx| {
                shell.open_project_directory(directory.clone(), cx);
            });
        })
    }
}

#[derive(Clone)]
struct HomeNavItem {
    route: Route,
    label: SharedString,
    icon: IconName,
    count: Option<usize>,
    active: bool,
    collapsed: bool,
    shell: WeakEntity<AppShell>,
}

impl Collapsible for HomeNavItem {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
}

impl SidebarItem for HomeNavItem {
    fn render(
        self,
        id: impl Into<ElementId>,
        _window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let size = theme.style.default_size;
        let label = self.label.clone();
        let shell = self.shell.clone();
        let route = self.route;
        let collapsed = self.collapsed;
        let active = self.active;
        let count = self.count;
        clickable(
            typography(
                h_flex()
                    .id(id)
                    .w_full()
                    .h(px(30.))
                    .gap_2()
                    .items_center()
                    .px(px(10.))
                    .rounded(theme.style.radius.md)
                    .role(Role::TreeItem)
                    .aria_label(label.clone())
                    .aria_selected(active)
                    .when(active, |row| {
                        row.bg(colors.state.selected).text_color(colors.accent.text)
                    })
                    .when(!active, |row| row.text_color(colors.text.secondary)),
                TypographyRole::Navigation,
                size,
                cx,
            ),
            true,
        )
        .when(!active, |row| {
            row.hover(|row| row.bg(colors.state.hover).text_color(colors.text.primary))
                .active(|row| row.bg(colors.state.pressed).text_color(colors.text.primary))
        })
        .when(collapsed, |row| {
            let tooltip = label.clone();
            row.justify_center()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        })
        .child(Icon::new(self.icon).small())
        .when(!collapsed, |row| {
            row.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label),
                    )
                    .when_some(count, |row, count| {
                        row.child(
                            typography(
                                Label::new(count.to_string()),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(colors.text.muted),
                        )
                    }),
            )
        })
        .on_click(move |_, _, cx| {
            let Some(shell) = shell.upgrade() else {
                logging::warn!("navigation item clicked after shell released");
                return;
            };
            shell.update(cx, |shell, cx| shell.navigate(route, cx));
        })
    }
}

#[derive(Clone)]
struct RecentProjectMenu {
    items: Vec<RecentProjectItem>,
    collapsed: bool,
}

impl RecentProjectMenu {
    fn new(items: Vec<RecentProjectItem>) -> Self {
        Self {
            items,
            collapsed: false,
        }
    }
}

impl Collapsible for RecentProjectMenu {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
}

impl SidebarItem for RecentProjectMenu {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let id = id.into();
        v_flex().id(id.clone()).role(Role::Tree).gap_2().children(
            self.items.into_iter().enumerate().map(|(index, item)| {
                item.collapsed(self.collapsed)
                    .render(format!("{}-{}", id, index), window, cx)
                    .into_any_element()
            }),
        )
    }
}

#[derive(Clone)]
struct HomeNavMenu {
    items: Vec<HomeNavItem>,
    collapsed: bool,
}

impl HomeNavMenu {
    fn new(items: Vec<HomeNavItem>) -> Self {
        Self {
            items,
            collapsed: false,
        }
    }
}

impl Collapsible for HomeNavMenu {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
}

impl SidebarItem for HomeNavMenu {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let id = id.into();
        v_flex().id(id.clone()).role(Role::Tree).gap_1().children(
            self.items.into_iter().enumerate().map(|(index, item)| {
                item.collapsed(self.collapsed)
                    .render(format!("{}-{}", id, index), window, cx)
                    .into_any_element()
            }),
        )
    }
}

#[derive(Clone)]
enum HomeSidebarSection {
    Navigation(Box<HomeNavMenu>),
    Recent(SidebarGroup<RecentProjectMenu>),
}

impl Collapsible for HomeSidebarSection {
    fn is_collapsed(&self) -> bool {
        match self {
            HomeSidebarSection::Navigation(menu) => menu.is_collapsed(),
            HomeSidebarSection::Recent(group) => group.is_collapsed(),
        }
    }

    fn collapsed(self, collapsed: bool) -> Self {
        match self {
            HomeSidebarSection::Navigation(menu) => {
                HomeSidebarSection::Navigation(Box::new(menu.collapsed(collapsed)))
            }
            HomeSidebarSection::Recent(group) => {
                HomeSidebarSection::Recent(group.collapsed(collapsed))
            }
        }
    }
}

impl SidebarItem for HomeSidebarSection {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        match self {
            HomeSidebarSection::Navigation(menu) => menu.render(id, window, cx).into_any_element(),
            HomeSidebarSection::Recent(group) => group.render(id, window, cx).into_any_element(),
        }
    }
}

pub struct AppShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    errors: Entity<ErrorCenter>,
    route: Route,
    previous_route: Route,
    last_settings_section: SettingsSection,
    sidebar_collapsed: bool,
    window_narrow: bool,
    palette: Entity<CommandPalette>,
    single: Option<tokio::sync::mpsc::Receiver<crate::shell::single_instance::LaunchRequest>>,
    home: Option<Entity<HomeView>>,
    projects: Option<Entity<ProjectsView>>,
    assets: Option<Entity<AssetLibraryView>>,
    plugins: Option<Entity<PluginsView>>,
    truman: Option<Entity<TrumanMapHomeView>>,
    welcome: Option<Entity<WelcomeView>>,
    projects_loaded: bool,
    workspace: Option<Entity<WorkspaceShell>>,
    settings: Option<Entity<SettingsShell>>,
    geometry_save: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AppShell {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        errors: Entity<ErrorCenter>,
        single: Option<tokio::sync::mpsc::Receiver<crate::shell::single_instance::LaunchRequest>>,
        workspace_argument: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let palette =
            cx.new(|cx| CommandPalette::new(app_state.clone(), prefs.clone(), window, cx));
        let route = if app_state.read(cx).project().is_some() {
            Route::Workspace
        } else {
            Route::Home
        };
        let window_narrow = window.bounds().size.width < px(NARROW_WINDOW_WIDTH);
        prefs.update(cx, |prefs, cx| {
            prefs.set_system_mode(resolved_mode(window.appearance()), cx);
        });
        let mut subscriptions = vec![
            cx.subscribe_in(
                &palette,
                window,
                |this, _, action: &PaletteAction, window, cx| match action {
                    PaletteAction::Navigate(route) => this.navigate(*route, cx),
                    PaletteAction::OpenProject(directory) => {
                        this.open_project_directory(directory.clone(), cx);
                    }
                    PaletteAction::OpenFile { target, .. } => {
                        let (snapshot, _) = this.app_state.read(cx).handle().subscribe();
                        if !action.applies_to_project(snapshot.project()) {
                            return;
                        }
                        this.navigate(Route::Workspace, cx);
                        this.route_view(window, cx);
                        if let Some(workspace) = &this.workspace {
                            workspace.update(cx, |workspace, cx| {
                                workspace.open_target(target.clone(), false, window, cx);
                            });
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &errors,
                window,
                |this, _, event: &ErrorSurfaced, window, cx| {
                    this.show_error(event.key, window, cx);
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                let mode = resolved_mode(window.appearance());
                this.prefs
                    .update(cx, |prefs, cx| prefs.set_system_mode(mode, cx));
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.window_bounds_changed(window, cx);
            }),
        ];
        subscriptions.push(cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::ProjectChanged => {
                    if this.app_state.read(cx).project().is_none() && this.route == Route::Workspace
                    {
                        this.navigate(Route::Home, cx);
                    }
                }
                AppStateEvent::ProjectsListChanged => {
                    if !this.projects_loaded {
                        this.projects_loaded = true;
                        if this.route == Route::Home
                            && this.app_state.read(cx).projects().is_empty()
                        {
                            this.navigate(Route::Welcome, cx);
                        }
                    }
                }
                AppStateEvent::SnapshotReplaced
                | AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        ));
        let mut shell = Self {
            app_state,
            prefs,
            errors,
            route,
            previous_route: Route::Home,
            last_settings_section: SettingsSection::General,
            sidebar_collapsed: window_narrow,
            window_narrow,
            palette,
            single,
            home: None,
            projects: None,
            assets: None,
            plugins: None,
            truman: None,
            welcome: None,
            projects_loaded: false,
            workspace: None,
            settings: None,
            geometry_save: None,
            _subscriptions: subscriptions,
        };
        for _url in crate::shell::menu_and_window::drain_protocol_urls() {
            logging::debug!(
                protocol = "openflow",
                "protocol link queued before plugin assembly"
            );
            window.push_notification(t!("menu.protocol_unavailable"), cx);
        }
        let close_state = shell.app_state.downgrade();
        crate::shell::menu_and_window::install_close_guard(window, close_state, cx);
        shell.subscribe_single_instance(cx);
        install_shell_actions(cx.weak_entity(), window.window_handle(), cx);
        if let Some(workspace) = workspace_argument {
            shell.open_project_directory(workspace, cx);
        }
        shell
    }

    fn window_bounds_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = window.window_bounds().get_bounds();
        let narrow = bounds.size.width < px(NARROW_WINDOW_WIDTH);
        if narrow != self.window_narrow {
            self.window_narrow = narrow;
            self.sidebar_collapsed = narrow;
            cx.notify();
        }
        let geometry = WindowGeometryState {
            x: Some(f32::from(bounds.origin.x)),
            y: Some(f32::from(bounds.origin.y)),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            fullscreen: window.is_fullscreen(),
        };
        let prefs = self.prefs.clone();
        self.geometry_save = Some(cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            prefs.update(cx, |prefs, cx| prefs.set_window_geometry(geometry, cx));
        }));
    }

    fn subscribe_single_instance(&mut self, cx: &mut Context<Self>) {
        let Some(mut receiver) = self.single.take() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Some(request) = receiver.recv().await {
                let Some(this) = this.upgrade() else {
                    break;
                };
                this.update(cx, |shell, cx| {
                    let has_protocol = !request.protocol_urls.is_empty();
                    crate::shell::menu_and_window::enqueue_protocol_urls(request.protocol_urls);
                    if has_protocol
                        && let Some(window) = cx.active_window()
                        && let Err(error) = window.update(cx, |_, window, cx| {
                            window.push_notification(t!("menu.protocol_unavailable"), cx);
                        })
                    {
                        logging::warn!(reason = ?error, "protocol notification window unavailable");
                    }
                    if let Some(workspace) = request.workspace {
                        shell.open_project_directory(workspace, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_project_directory(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .open_project(app::ProjectLocation::new(directory))
                .await;
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |shell, cx| match result {
                Ok(_) => shell.navigate(Route::Workspace, cx),
                Err(error) => ErrorCenter::report("shell.open_project", error, cx),
            });
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == self.route {
            return;
        }
        if let Route::Settings(_) = self.route
            && let Some(settings) = &self.settings
        {
            self.last_settings_section = settings.read(cx).current_section();
        }
        if let Route::Settings(section) = route {
            self.last_settings_section = section;
            if let Some(settings) = &self.settings {
                settings.update(cx, |settings, cx| settings.select_section(section, cx));
            }
        }
        if let (Route::Workspace, Some(workspace)) = (route, &self.workspace) {
            workspace.update(cx, |workspace, cx| workspace.activate(cx));
        }
        logging::debug!(from = ?self.route, to = ?route, "route changed");
        self.previous_route = previous_route_after(self.route, self.previous_route);
        self.route = route;
        cx.notify();
    }

    pub fn navigate_back(&mut self, cx: &mut Context<Self>) {
        let has_project = self.app_state.read(cx).project().is_some();
        self.navigate(back_target(self.previous_route, has_project), cx);
    }

    pub fn current_route(&self) -> Route {
        self.route
    }

    pub fn sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.sidebar_collapsed = collapsed;
        cx.notify();
    }

    fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.palette
            .update(cx, |palette, cx| palette.open(mode, window, cx));
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.navigate(Route::Settings(self.last_settings_section), cx);
    }

    pub fn snapshot_open_overlay(
        &mut self,
        overlay: SnapshotOverlay,
        file_path: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.navigate(overlay.route(), cx);
        self.route_view(window, cx);
        match overlay {
            SnapshotOverlay::NewProject => {
                crate::home::new_project::show_new_project_dialog(
                    None,
                    self.app_state.clone(),
                    window,
                    cx,
                );
                Ok(())
            }
            SnapshotOverlay::CommandPalette => {
                self.open_palette(PaletteMode::All, window, cx);
                Ok(())
            }
            SnapshotOverlay::QuickOpen => {
                self.open_palette(PaletteMode::Files, window, cx);
                Ok(())
            }
            SnapshotOverlay::ProjectsRename => match self.projects.as_ref() {
                Some(projects) => {
                    projects.update(cx, |projects, cx| projects.snapshot_open_rename(window, cx))
                }
                None => Err("projects view is unavailable".to_owned()),
            },
            SnapshotOverlay::WorkspaceFileRename | SnapshotOverlay::WorkspaceFileDeleteConfirm => {
                let Some(workspace) = self.workspace.as_ref() else {
                    return Err("workspace view is unavailable".to_owned());
                };
                let Some(path) = file_path else {
                    return Err("this overlay needs a project file path".to_owned());
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.snapshot_open_file_dialog(overlay, path, window, cx)
                })
            }
            SnapshotOverlay::SettingsAddConnector
            | SnapshotOverlay::SettingsTextProviderEditor
            | SnapshotOverlay::SettingsTextModelEditor
            | SnapshotOverlay::SettingsMediaConfigure
            | SnapshotOverlay::SettingsMediaCostReminder
            | SnapshotOverlay::SettingsLogsExport => match self.settings.as_ref() {
                Some(settings) => settings.update(cx, |settings, cx| {
                    settings.snapshot_open_overlay(overlay, window, cx)
                }),
                None => Err("settings view is unavailable".to_owned()),
            },
            SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu => {
                Err(format!("{} opens through window input", overlay.slug()))
            }
        }
    }

    fn pick_project_directory(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            let directory = folder.path().to_path_buf();
            if let Some(this) = this.upgrade() {
                this.update(cx, |shell, cx| shell.open_project_directory(directory, cx));
            }
        })
        .detach();
    }

    fn show_error(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.errors.read(cx).item(key).cloned() else {
            return;
        };
        let localized = crate::i18n::localize_error(&item.error);
        if item.blocking {
            let errors = self.errors.clone();
            window.open_alert_dialog(cx, move |alert, window, cx| {
                let errors = errors.clone();
                let dismiss_errors = errors.clone();
                let confirm_errors = errors.clone();
                let width = dialog_width(px(440.), window);
                alert_dialog_style(alert, width, cx)
                    .title(localized.message.clone())
                    .description(t!("shell.error.id", id = localized.error_id.clone()))
                    .on_ok(move |_, _, cx| {
                        confirm_errors.update(cx, |errors, cx| {
                            errors.dismiss_key(key, cx);
                        });
                        true
                    })
                    .footer(
                        DialogFooter::new().child(
                            action_button(
                                SharedString::from(format!("error-dismiss-{key}")),
                                true,
                                cx,
                            )
                            .primary()
                            .label(t!("shell.action.close"))
                            .on_click(move |_, window, cx| {
                                dismiss_errors.update(cx, |errors, cx| {
                                    errors.dismiss_key(key, cx);
                                });
                                window.close_dialog(cx);
                            }),
                        ),
                    )
            });
            return;
        }
        let title = if item.count > 1 {
            t!(
                "shell.error.repeated",
                message = localized.message.clone(),
                count = item.count
            )
            .into_owned()
        } else {
            localized.message.clone()
        };
        let details = localized.clone();
        let errors = self.errors.clone();
        let shell = cx.weak_entity();
        let action = item.action;
        let handler = item.handler.clone();
        let mut notification = notification_style(
            Notification::error(title).id1::<ErrorCenter>(ElementId::from(key as usize)),
            cx,
        )
        .autohide(false)
        .content(move |_, _, cx| {
            v_flex()
                .gap_1()
                .when_some(details.external_quote.clone(), |content, quote| {
                    content.child(
                        typography(
                            Label::new(quote),
                            TypographyRole::Caption,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(cx.global::<AppTheme>().colors.text.muted),
                    )
                })
                .child(
                    typography(
                        Label::new(t!("shell.error.id", id = details.error_id.clone())),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    )
                    .text_color(cx.global::<AppTheme>().colors.text.muted),
                )
                .into_any_element()
        })
        .on_close(move |_, cx| {
            errors.update(cx, |errors, cx| errors.dismiss_key(key, cx));
        });
        let action_label = match (action, &handler) {
            (Some(ErrorRecoveryAction::OpenSettings), _) => Some(t!("shell.action.open_settings")),
            (Some(ErrorRecoveryAction::Retry), Some(_)) => Some(t!("shell.action.retry")),
            (Some(ErrorRecoveryAction::Reload), Some(_)) => Some(t!("shell.action.reload")),
            (Some(ErrorRecoveryAction::SaveCopy), Some(_)) => Some(t!("shell.action.save_copy")),
            (Some(ErrorRecoveryAction::Retry), None)
            | (Some(ErrorRecoveryAction::Reload), None)
            | (Some(ErrorRecoveryAction::SaveCopy), None)
            | (Some(ErrorRecoveryAction::Close), _)
            | (None, _) => None,
        };
        if let Some(label) = action_label {
            let label = SharedString::from(label.into_owned());
            notification = notification.action(move |_, _, cx| {
                let shell = shell.clone();
                let handler = handler.clone();
                action_button("error-recovery", true, cx)
                    .outline()
                    .small()
                    .label(label.clone())
                    .on_click(move |_, _, cx| match (&handler, action) {
                        (Some(handler), _) => handler.run(cx),
                        (None, Some(ErrorRecoveryAction::OpenSettings)) => {
                            if let Some(shell) = shell.upgrade() {
                                shell.update(cx, |shell, cx| shell.open_settings(cx));
                            }
                        }
                        (None, _) => {}
                    })
            });
        }
        window.push_notification(notification, cx);
    }

    fn route_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        let subscriptions = &mut self._subscriptions;
        match self.route {
            Route::Home => ensure_view(&mut self.home, subscriptions, window, cx, |window, cx| {
                cx.new(|cx| HomeView::new(app_state, prefs, window, cx))
            })
            .into(),
            Route::Projects => ensure_view(
                &mut self.projects,
                subscriptions,
                window,
                cx,
                |window, cx| cx.new(|cx| ProjectsView::new(app_state, prefs, window, cx)),
            )
            .into(),
            Route::Assets => {
                ensure_view(&mut self.assets, subscriptions, window, cx, |window, cx| {
                    cx.new(|cx| AssetLibraryView::new_page(app_state, prefs, window, cx))
                })
                .into()
            }
            Route::Plugins => ensure_view(
                &mut self.plugins,
                subscriptions,
                window,
                cx,
                |window, cx| cx.new(|cx| PluginsView::new(window, cx)),
            )
            .into(),
            Route::TrumanMap => {
                ensure_view(&mut self.truman, subscriptions, window, cx, |window, cx| {
                    cx.new(|cx| TrumanMapHomeView::new(app_state, window, cx))
                })
                .into()
            }
            Route::Welcome => ensure_view(
                &mut self.welcome,
                subscriptions,
                window,
                cx,
                |window, cx| cx.new(|cx| WelcomeView::new(app_state, prefs, window, cx)),
            )
            .into(),
            Route::Workspace => ensure_view(
                &mut self.workspace,
                subscriptions,
                window,
                cx,
                |window, cx| cx.new(|cx| WorkspaceShell::new(app_state, prefs, window, cx)),
            )
            .into(),
            Route::Settings(section) => {
                let created = self.settings.is_none();
                let settings = ensure_view(
                    &mut self.settings,
                    subscriptions,
                    window,
                    cx,
                    |window, cx| {
                        cx.new(|cx| SettingsShell::new(section, app_state, prefs, window, cx))
                    },
                );
                if created {
                    self._subscriptions.push(
                        cx.subscribe(&settings, |this, _, _: &NavigateBack, cx| {
                            this.navigate_back(cx)
                        }),
                    );
                }
                settings.into()
            }
        }
    }

    fn recent_status_color(&self, directory: &std::path::Path, cx: &App) -> Hsla {
        let state = self.app_state.read(cx);
        let is_current = state
            .project()
            .is_some_and(|project| project.directory() == directory);
        if !is_current {
            return cx.theme().muted_foreground;
        }
        if !state.approvals().is_empty() {
            return cx.theme().warning;
        }
        let running = state.tasks().iter().any(|task| {
            matches!(
                task.state(),
                app::TaskState::Queued | app::TaskState::Running
            )
        });
        if running {
            cx.theme().primary
        } else {
            cx.theme().success
        }
    }

    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.sidebar_collapsed;
        let current = self.route;
        let projects = self.app_state.read(cx).projects();
        let project_count = projects.len();
        let recent = projects
            .iter()
            .take(5)
            .map(|project| (project.name().to_owned(), project.directory().to_path_buf()))
            .collect::<Vec<_>>();
        let nav_items = [
            (Route::Home, "shell.sidebar.home", IconName::House, None),
            (
                Route::Projects,
                "shell.sidebar.projects",
                IconName::Folder,
                Some(project_count),
            ),
            (
                Route::Assets,
                "shell.sidebar.assets",
                IconName::Images,
                None,
            ),
            (
                Route::Plugins,
                "shell.sidebar.plugins",
                IconName::Puzzle,
                None,
            ),
            (
                Route::TrumanMap,
                "shell.sidebar.truman_map",
                IconName::Box,
                None,
            ),
        ];
        let shell = cx.weak_entity();
        let navigation = HomeNavMenu::new(
            nav_items
                .into_iter()
                .map(|(route, label, icon, count)| HomeNavItem {
                    route,
                    label: t!(label).into(),
                    icon,
                    count,
                    active: current == route || (route == Route::Home && current == Route::Welcome),
                    collapsed: false,
                    shell: shell.clone(),
                })
                .collect(),
        );
        let mut sections = vec![HomeSidebarSection::Navigation(Box::new(navigation))];
        if !recent.is_empty() {
            let shell = cx.weak_entity();
            let items = recent
                .into_iter()
                .map(|(name, directory)| {
                    let color = self.recent_status_color(&directory, cx);
                    RecentProjectItem {
                        name: name.into(),
                        directory,
                        color,
                        shell: shell.clone(),
                        collapsed: false,
                    }
                })
                .collect::<Vec<_>>();
            sections.push(HomeSidebarSection::Recent(
                SidebarGroup::new(t!("shell.sidebar.recent").into_owned())
                    .child(RecentProjectMenu::new(items)),
            ));
        }
        let collapse_label = if collapsed {
            t!("shell.sidebar.expand")
        } else {
            t!("shell.sidebar.collapse")
        };
        let search_label = t!("shell.sidebar.search");
        let app_theme = cx.global::<AppTheme>();
        let header = v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .when(!collapsed, |row| {
                        row.child(brand_header(collapsed, window, cx))
                    })
                    .child(
                        icon_button(
                            "sidebar-toggle",
                            Icon::new(if collapsed {
                                IconName::PanelLeftOpen
                            } else {
                                IconName::PanelLeftClose
                            }),
                            collapse_label.clone(),
                            true,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_sidebar_collapsed(!this.sidebar_collapsed, cx);
                        })),
                    ),
            )
            .child(
                action_button("sidebar-search", true, cx)
                    .w_full()
                    .bg(app_theme.colors.surface.sunken)
                    .border_color(app_theme.colors.border.default)
                    .text_color(app_theme.colors.text.muted)
                    .accessibility_label(search_label.clone())
                    .tooltip(search_label.clone())
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .when(collapsed, |row| row.justify_center())
                            .child(Icon::new(IconName::Search).small())
                            .when(!collapsed, |row| {
                                row.child(
                                    typography(
                                        Label::new(search_label),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )
                                    .min_w_0()
                                    .truncate(),
                                )
                            }),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette(PaletteMode::All, window, cx);
                    })),
            );
        let settings_label = t!("shell.sidebar.settings");
        let footer = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .when(!collapsed, |footer| {
                footer.child(
                    v_flex()
                        .min_w_0()
                        .child(typography(
                            Label::new(t!("shell.sidebar.local_workspace")),
                            TypographyRole::Caption,
                            ControlSize::Small,
                            cx,
                        ))
                        .child(
                            typography(
                                Label::new(t!("shell.sidebar.local_model_disabled")),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            )
                            .text_color(cx.global::<AppTheme>().colors.text.muted),
                        ),
                )
            })
            .child(
                icon_button(
                    "sidebar-settings",
                    Icon::new(IconName::Settings),
                    settings_label,
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            );
        Sidebar::new("home-sidebar")
            .w(px(232.0))
            .collapsed(collapsed)
            .header(header)
            .children(sections)
            .footer(footer)
    }
}

fn on_shell_action<A: Action>(
    shell: WeakEntity<AppShell>,
    window: AnyWindowHandle,
    cx: &mut App,
    handler: impl Fn(&mut AppShell, &mut Window, &mut Context<AppShell>) + 'static,
) {
    let handler = std::rc::Rc::new(handler);
    cx.on_action(move |_: &A, cx| {
        let shell = shell.clone();
        let handler = handler.clone();
        cx.defer(move |cx| {
            let Some(shell) = shell.upgrade() else {
                return;
            };
            if let Err(error) = window.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| handler(shell, window, cx));
            }) {
                logging::warn!(reason = ?error, "shell action window unavailable");
            }
        });
    });
}

fn install_shell_actions(shell: WeakEntity<AppShell>, window: AnyWindowHandle, cx: &mut App) {
    on_shell_action::<OpenCommandPalette>(shell.clone(), window, cx, |shell, window, cx| {
        shell.open_palette(PaletteMode::All, window, cx);
    });
    on_shell_action::<QuickOpen>(shell.clone(), window, cx, |shell, window, cx| {
        shell.open_palette(PaletteMode::Files, window, cx);
    });
    on_shell_action::<OpenSettings>(shell.clone(), window, cx, |shell, _, cx| {
        shell.open_settings(cx);
    });
    on_shell_action::<OpenProject>(shell.clone(), window, cx, |shell, _, cx| {
        shell.pick_project_directory(cx);
    });
    on_shell_action::<NewProject>(shell.clone(), window, cx, |shell, window, cx| {
        let dialog = crate::home::new_project::show_new_project_dialog(
            None,
            shell.app_state.clone(),
            window,
            cx,
        );
        cx.subscribe(&dialog, |shell, _, event: &Navigate, cx| {
            shell.navigate(event.0, cx);
        })
        .detach();
    });
    on_shell_action::<OpenGithub>(shell.clone(), window, cx, |shell, _, cx| {
        let handle = shell.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle
                .open_url("https://github.com/OpenflowAI/Openflow")
                .await
            {
                cx.update(|cx| ErrorCenter::report("shell.open_github", error, cx));
            }
        })
        .detach();
    });
    on_shell_action::<MinimizeWindow>(shell.clone(), window, cx, |_, window, _| {
        window.minimize_window();
    });
    on_shell_action::<ZoomWindow>(shell, window, cx, |_, window, _| window.zoom_window());
}

fn ensure_view<T: EventEmitter<Navigate> + Render>(
    slot: &mut Option<Entity<T>>,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<AppShell>,
    create: impl FnOnce(&mut Window, &mut Context<AppShell>) -> Entity<T>,
) -> Entity<T> {
    if let Some(view) = slot {
        return view.clone();
    }
    let view = create(window, cx);
    subscriptions.push(cx.subscribe(&view, |this, _, event: &Navigate, cx| {
        this.navigate(event.0, cx);
    }));
    *slot = Some(view.clone());
    view
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route_view = self.route_view(window, cx);
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .child(route_view.cached(StyleRefinement::default().size_full()))
            .child(self.palette.clone());
        h_flex()
            .items_stretch()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(self.route.shows_home_sidebar(), |root| {
                root.child(self.sidebar(window, cx))
            })
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::{Route, SettingsSection, back_target, previous_route_after, resolved_mode};
    use gpui_kit::WindowAppearance;
    use theme::ResolvedMode;

    #[test]
    fn settings_back_returns_to_the_route_settings_was_opened_from() {
        let previous = previous_route_after(Route::Workspace, Route::Home);
        assert_eq!(previous, Route::Workspace);
        let previous = previous_route_after(Route::Settings(SettingsSection::General), previous);
        assert_eq!(previous, Route::Workspace);
    }

    #[test]
    fn back_skips_a_workspace_whose_project_closed() {
        assert_eq!(back_target(Route::Workspace, true), Route::Workspace);
        assert_eq!(back_target(Route::Workspace, false), Route::Home);
        assert_eq!(back_target(Route::Assets, false), Route::Assets);
    }

    #[test]
    fn window_appearance_maps_to_theme_mode() {
        assert_eq!(resolved_mode(WindowAppearance::Light), ResolvedMode::Light);
        assert_eq!(
            resolved_mode(WindowAppearance::VibrantDark),
            ResolvedMode::Dark
        );
    }

    #[test]
    fn home_sidebar_is_hidden_in_workspace_and_settings() {
        assert!(Route::Projects.shows_home_sidebar());
        assert!(!Route::Workspace.shows_home_sidebar());
        assert!(!Route::Settings(SettingsSection::About).shows_home_sidebar());
    }
}
