use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::base::{
    ReduceMotionPreference, apply_system_reduce_motion, h_flex, set_reduce_motion_preference,
    v_flex,
};
use gpui_kit::component::Size as ControlSize;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::Button;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::label::Label;
use gpui_kit::component::{Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, ResolvedMode, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::media::audio::MiniPlayer;
use crate::design::media::playback as media_playback;
use crate::design::media::viewer::MediaViewer;
use crate::design::toast::{Toast, ToastLayer};
use crate::design::{
    AppDialog, AppSidebar, DialogActions, DialogVariant, IconButton, InlineAlert, NavItem,
    NavSection, StatusTone, TaskCenterPopover, typography,
};
use crate::home::assets::AssetLibraryView;
use crate::home::home::{HomeView, PrevizHomeView};
use crate::home::new_project::{
    FolderPick, OpenProjectCallback, open_project_with_prompts, pick_folder,
    show_legacy_migration_dialog, show_legacy_migration_result_dialog, surface_picker_failure,
};
use crate::home::plugins::{OpenPluginSettings, PluginsView};
use crate::home::projects::ProjectsView;
use crate::home::welcome::WelcomeView;
use crate::motion::{self, MotionEasing};
use crate::settings::shell_and_general::SettingsShell;
use crate::shell::command_palette::{CommandPalette, PaletteAction, PaletteMode};
use crate::shell::menu_and_window::{
    CycleRegionBackward, CycleRegionForward, MinimizeWindow, NewProject, OpenCommandPalette,
    OpenGithub, OpenProject, OpenSettings, QuickOpen, ToggleSidebar, ZoomWindow,
};
use crate::snapshot::SnapshotOverlay;
use crate::state::{
    AppState, AppStateEvent, ErrorCenter, ErrorChannel, ErrorRecoveryAction, ErrorSurfaced,
    UiPreferences, WindowGeometryState,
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
            SettingsSection::General => concept(Concept::GeneralSettings),
            SettingsSection::TextModels => concept(Concept::Model),
            SettingsSection::MediaModels => concept(Concept::MediaModels),
            SettingsSection::Appearance => concept(Concept::Appearance),
            SettingsSection::Personalization => concept(Concept::Personalization),
            SettingsSection::Connectors => concept(Concept::Connector),
            SettingsSection::Plugins => concept(Concept::Plugins),
            SettingsSection::Developer => concept(Concept::Terminal),
            SettingsSection::Logs => concept(Concept::Logs),
            SettingsSection::About => concept(Concept::About),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Projects,
    Assets,
    Plugins,
    Previz,
    Welcome,
    Workspace,
    Settings(SettingsSection),
}

impl Route {
    pub fn shows_home_sidebar(self) -> bool {
        match self {
            Route::Home | Route::Projects | Route::Assets | Route::Plugins | Route::Previz => true,
            Route::Welcome | Route::Workspace | Route::Settings(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteTransitionDirection {
    Sibling,
    Forward,
    Backward,
}

fn route_transition_direction(from: Route, to: Route) -> RouteTransitionDirection {
    match (from.shows_home_sidebar(), to.shows_home_sidebar()) {
        (true, false) => RouteTransitionDirection::Forward,
        (false, true) => RouteTransitionDirection::Backward,
        (true, true) | (false, false) => RouteTransitionDirection::Sibling,
    }
}

pub(crate) fn content_transition(
    stage: Div,
    id: &'static str,
    generation: u64,
    direction: RouteTransitionDirection,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    if generation == 0 {
        return stage;
    }
    let active = window.is_window_active();
    let now = cx.background_executor().now();
    let started = window.use_keyed_state((id, generation), cx, |_, _| active.then_some(now));
    let Some(started) = *started.read(cx) else {
        return stage;
    };
    sample_content_transition(stage, direction, started, window, cx)
}

pub(crate) fn sample_content_transition(
    stage: Div,
    direction: RouteTransitionDirection,
    started: Instant,
    window: &Window,
    cx: &App,
) -> Div {
    if !window.is_window_active() {
        return stage;
    }
    let tokens = cx.global::<AppTheme>().style.motion;
    let elapsed = cx
        .background_executor()
        .now()
        .saturating_duration_since(started);
    let reduced = cx.reduce_motion();
    let duration = if reduced || direction == RouteTransitionDirection::Sibling {
        tokens.fast
    } else {
        tokens.normal
    };
    if elapsed >= duration {
        return stage;
    }
    let progress = motion::easing(MotionEasing::Enter, cx)
        .sample(elapsed.as_secs_f32() / duration.as_secs_f32());
    let (starting_opacity, offset) = match direction {
        RouteTransitionDirection::Sibling => (0.85, Pixels::ZERO),
        RouteTransitionDirection::Forward => (0., tokens.distance_medium),
        RouteTransitionDirection::Backward => (0., -tokens.distance_medium),
    };
    request_motion_frame(window);
    stage
        .relative()
        .when(!reduced, |stage| stage.left(offset * (1. - progress)))
        .opacity(starting_opacity + (1. - starting_opacity) * progress)
}

pub(crate) fn request_motion_frame(window: &Window) {
    let view = window.current_view();
    window.on_next_frame(move |window, cx| {
        if window.is_window_active() {
            cx.notify(view);
        }
    });
}

#[derive(Clone, Debug)]
pub struct Navigate(pub Route);

#[derive(Clone, Copy, Debug)]
pub struct NavigateBack;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShellRegion {
    Sidebar,
    Main,
}

const SIDEBAR_COLLAPSED_SETTING: [&str; 3] = ["settings", "ui", "sidebar_collapsed"];
const REDUCE_MOTION_SETTING: [&str; 3] = ["settings", "ui", "reduce_motion"];
const GEOMETRY_SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);

pub(crate) fn stored_reduce_motion(value: Option<&str>) -> ReduceMotionPreference {
    match value {
        Some("reduce") => ReduceMotionPreference::Reduce,
        Some("allow") => ReduceMotionPreference::Allow,
        _ => ReduceMotionPreference::System,
    }
}

pub(crate) fn reduce_motion_value(preference: ReduceMotionPreference) -> &'static str {
    match preference {
        ReduceMotionPreference::Reduce => "reduce",
        ReduceMotionPreference::Allow => "allow",
        ReduceMotionPreference::System => "system",
    }
}

fn adjacent_region(current: ShellRegion, _forward: bool, has_sidebar: bool) -> ShellRegion {
    if !has_sidebar {
        return ShellRegion::Main;
    }
    match current {
        ShellRegion::Sidebar => ShellRegion::Main,
        ShellRegion::Main => ShellRegion::Sidebar,
    }
}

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
        | Route::Previz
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
    let size = control_size(cx);
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(crate::assets::logo_mark(24.0, window, cx))
        .when(!collapsed, |header| {
            header.child(
                typography(Label::new("Openflow"), TypographyRole::Control, size, cx)
                    .font_weight(FontWeight::SEMIBOLD),
            )
        })
}

fn search_shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    }
}

fn error_copy_report(message: &str, code: &str, id: &str) -> String {
    format!("{message}\n{code}\n{id}")
}

fn error_copy_button(id: impl Into<ElementId>, report: String) -> IconButton {
    IconButton::new(id, concept(Concept::Copy), t!("shell.action.copy"))
        .with_size(ControlSize::Small)
        .confirming(concept(Concept::Copied))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(report.clone()));
        })
}

pub struct AppShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    errors: Entity<ErrorCenter>,
    window: AnyWindowHandle,
    route: Route,
    route_generation: u64,
    route_transition: RouteTransitionDirection,
    previous_route: Route,
    last_settings_section: SettingsSection,
    sidebar_collapsed: bool,
    sidebar_expanded: bool,
    sidebar_user_set: bool,
    window_narrow: bool,
    region: ShellRegion,
    sidebar_focus: FocusHandle,
    main_focus: FocusHandle,
    reduce_motion_hydrated: bool,
    palette: Entity<CommandPalette>,
    tasks: Entity<TaskCenterPopover>,
    tasks_rail: Entity<TaskCenterPopover>,
    single: Option<tokio::sync::mpsc::Receiver<crate::shell::single_instance::LaunchRequest>>,
    home: Option<Entity<HomeView>>,
    projects: Option<Entity<ProjectsView>>,
    assets: Option<Entity<AssetLibraryView>>,
    plugins: Option<Entity<PluginsView>>,
    previz: Option<Entity<PrevizHomeView>>,
    welcome: Option<Entity<WelcomeView>>,
    projects_loaded: bool,
    workspace: Option<Entity<WorkspaceShell>>,
    mini_player: Entity<MiniPlayer>,
    settings: Option<Entity<SettingsShell>>,
    pending_plugin_settings: Option<app::PluginId>,
    snapshot_plugin_install_path: Option<PathBuf>,
    port_bridge: Option<Arc<crate::platform::UiPortBridge>>,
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
        ToastLayer::register(cx);
        MediaViewer::register(cx);
        UiPreferences::install_global(prefs.clone(), cx);
        let palette =
            cx.new(|cx| CommandPalette::new(app_state.clone(), prefs.clone(), window, cx));
        let route = if app_state.read(cx).project().is_some() {
            Route::Workspace
        } else {
            Route::Home
        };
        let window_narrow = crate::layout::WindowClass::from_width(window.bounds().size.width)
            == crate::layout::WindowClass::Compact;
        let sidebar_focus = cx.focus_handle();
        let main_focus = cx.focus_handle();
        let tasks = cx.new(|cx| TaskCenterPopover::new(app_state.clone(), cx));
        let tasks_rail =
            cx.new(|cx| TaskCenterPopover::new(app_state.clone(), cx).icon_only_trigger(true));
        let system_mode = resolved_mode(window.appearance());
        crate::platform::set_application_icon_for_mode(system_mode);
        prefs.update(cx, |prefs, cx| {
            prefs.set_system_mode(system_mode, cx);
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
                    PaletteAction::OpenFile { path, .. } => {
                        let (snapshot, _) = this.app_state.read(cx).handle().subscribe();
                        if !action.applies_to_project(snapshot.project()) {
                            return;
                        }
                        this.navigate(Route::Workspace, cx);
                        this.ensure_route_view(window, cx);
                        if let Some(workspace) = &this.workspace {
                            workspace.update(cx, |workspace, cx| {
                                workspace.open_project_file(path.clone(), window, cx);
                            });
                        }
                    }
                },
            ),
            cx.observe(&errors, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &errors,
                window,
                |this, _, event: &ErrorSurfaced, window, cx| {
                    this.show_error(event.key, window, cx);
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                let mode = resolved_mode(window.appearance());
                crate::platform::set_application_icon_for_mode(mode);
                this.prefs
                    .update(cx, |prefs, cx| prefs.set_system_mode(mode, cx));
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.window_bounds_changed(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                if let Some(bridge) = &this.port_bridge {
                    bridge.set_window_focused(active);
                }
                if active {
                    apply_system_reduce_motion(cx);
                    if !this.reduce_motion_hydrated {
                        this.load_reduce_motion_preference(cx);
                    }
                }
            }),
        ];
        subscriptions.push(cx.observe(&app_state, |this, app_state, cx| {
            crate::home::home::persist_generation_milestone(&app_state, &this.prefs, cx);
        }));
        subscriptions.push(cx.observe(&prefs, |this, prefs, cx| {
            crate::home::home::persist_generation_milestone(&this.app_state, &prefs, cx);
        }));
        subscriptions.push(cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &AppStateEvent, window, cx| match event {
                AppStateEvent::ProjectChanged => {
                    media_playback::stop_current(cx);
                    crate::design::media::extract::ExtractionService::clear_global(cx);
                    if this.app_state.read(cx).project().is_none() && this.route == Route::Workspace
                    {
                        this.navigate(Route::Home, cx);
                    }
                }
                AppStateEvent::ExternalChange { path, .. } => {
                    media_playback::stop_matching_path(cx, std::path::Path::new(path.as_str()));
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
                    cx.notify();
                }
                AppStateEvent::TasksUpdated => cx.notify(),
                AppStateEvent::SnapshotReplaced => {
                    if this.app_state.read(cx).project().is_none() && this.route == Route::Workspace
                    {
                        this.navigate(Route::Home, cx);
                    }
                    cx.notify();
                }
                AppStateEvent::OpenGenerationNode => this.handle_open_generation_node(window, cx),
                AppStateEvent::DocumentChanged
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::UpdateChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::SessionOpenRequested => {}
            },
        ));
        let mini_player = cx.new(MiniPlayer::new);
        let mut shell = Self {
            app_state,
            prefs,
            errors,
            window: window.window_handle(),
            route,
            route_generation: 0,
            route_transition: RouteTransitionDirection::Sibling,
            previous_route: Route::Home,
            last_settings_section: SettingsSection::General,
            sidebar_collapsed: window_narrow,
            sidebar_expanded: !window_narrow,
            sidebar_user_set: false,
            window_narrow,
            region: if route.shows_home_sidebar() {
                ShellRegion::Sidebar
            } else {
                ShellRegion::Main
            },
            sidebar_focus,
            main_focus,
            reduce_motion_hydrated: false,
            palette,
            tasks,
            tasks_rail,
            single,
            home: None,
            projects: None,
            assets: None,
            plugins: None,
            previz: None,
            welcome: None,
            projects_loaded: false,
            workspace: None,
            mini_player,
            settings: None,
            pending_plugin_settings: None,
            snapshot_plugin_install_path: None,
            port_bridge: None,
            geometry_save: None,
            _subscriptions: subscriptions,
        };
        for _url in crate::shell::menu_and_window::drain_protocol_urls() {
            logging::debug!(
                protocol = "openflow",
                "protocol link queued before plugin assembly"
            );
            window.defer(cx, |window, cx| {
                Toast::info(t!("menu.protocol_unavailable")).push(window, cx);
            });
        }
        let close_state = shell.app_state.downgrade();
        crate::shell::menu_and_window::install_close_guard(window, close_state, cx);
        shell.subscribe_single_instance(cx);
        shell.load_sidebar_preference(cx);
        shell.load_reduce_motion_preference(cx);
        install_shell_actions(cx.weak_entity(), window.window_handle(), cx);
        let refused_legacy = shell
            .app_state
            .read(cx)
            .handle()
            .take_refused_legacy_project();
        shell.ensure_route_view(window, cx);
        if let Some(workspace) = workspace_argument {
            shell.open_project_directory(workspace, cx);
        } else if let Some(directory) = refused_legacy {
            shell.offer_refused_legacy_project(directory, window, cx);
        }
        shell
    }

    pub fn attach_port_bridge(
        &mut self,
        bridge: Arc<crate::platform::UiPortBridge>,
        window: &Window,
    ) {
        bridge.set_window_focused(window.is_window_active());
        self.port_bridge = Some(bridge);
    }

    fn window_bounds_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = window.window_bounds().get_bounds();
        let narrow = crate::layout::WindowClass::from_width(bounds.size.width)
            == crate::layout::WindowClass::Compact;
        if narrow != self.window_narrow {
            self.window_narrow = narrow;
            self.sidebar_collapsed = narrow || !self.sidebar_expanded;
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
            cx.background_executor().timer(GEOMETRY_SAVE_DEBOUNCE).await;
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
                        && let Err(error) = shell.window.update(cx, |_, window, cx| {
                            Toast::info(t!("menu.protocol_unavailable")).push(window, cx);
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
        let app_state = self.app_state.clone();
        cx.spawn(async move |this, cx| {
            let navigate = this.clone();
            let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(this) = navigate.upgrade() {
                    this.update(cx, |shell, cx| shell.navigate(Route::Workspace, cx));
                }
            });
            open_project_with_prompts(app_state, directory, on_opened, cx).await;
        })
        .detach();
    }

    fn handle_open_generation_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.app_state.read(cx).pending_generation_node().cloned() else {
            return;
        };
        let current_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        if let Some(directory) = pending
            .directory()
            .filter(|directory| current_directory.as_deref() != Some(*directory))
        {
            let directory = directory.to_path_buf();
            let app_state = self.app_state.clone();
            let shell = cx.weak_entity();
            cx.spawn(async move |_this, cx| {
                let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
                    if let Some(shell) = shell.upgrade() {
                        shell.update(cx, |shell, cx| {
                            shell.navigate(Route::Workspace, cx);
                        });
                    }
                });
                open_project_with_prompts(app_state, directory, on_opened, cx).await;
            })
            .detach();
            return;
        }
        if self.app_state.read(cx).project().is_none() {
            return;
        }
        self.navigate(Route::Workspace, cx);
        drop(self.ensure_route_view(window, cx));
        if let Some(workspace) = self.workspace.clone() {
            workspace.update(cx, |workspace, cx| {
                workspace.open_pending_generation_node(window, cx);
            });
        }
    }

    fn offer_refused_legacy_project(
        &mut self,
        directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        cx.spawn_in(window, async move |this, cx| {
            let inspection = match handle.inspect_legacy_project(&directory).await {
                Ok(Some(inspection)) => inspection,
                Ok(None) => return,
                Err(error) => {
                    if let Err(report) = cx.update(|_, cx| {
                        ErrorCenter::report("projects.open", error, cx);
                    }) {
                        logging::warn!(reason = ?report, "legacy project inspect error window unavailable");
                    }
                    return;
                }
            };
            let navigate = this.clone();
            let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(this) = navigate.upgrade() {
                    this.update(cx, |shell, cx| shell.navigate(Route::Workspace, cx));
                }
            });
            if let Err(error) = cx.update(|window, cx| {
                show_legacy_migration_dialog(app_state, inspection, on_opened, window, cx);
            }) {
                logging::warn!(reason = ?error, "refused legacy migration dialog failed");
            }
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == self.route {
            return;
        }
        self.route_generation = self.route_generation.wrapping_add(1);
        self.route_transition = route_transition_direction(self.route, route);
        if self.route_transition == RouteTransitionDirection::Backward {
            if route == Route::Projects
                && let Some(projects) = &self.projects
            {
                projects.update(cx, |projects, cx| projects.skip_reveal(cx));
            }
            if route == Route::Assets
                && let Some(assets) = &self.assets
            {
                assets.update(cx, |assets, cx| assets.skip_reveal(cx));
            }
            if route == Route::Plugins
                && let Some(plugins) = &self.plugins
            {
                plugins.update(cx, |plugins, cx| plugins.skip_reveal(cx));
            }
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
        if let (Route::Assets, Some(assets)) = (route, &self.assets) {
            assets.update(cx, |assets, cx| assets.refresh_on_open(cx));
        }
        logging::debug!(from = ?self.route, to = ?route, "route changed");
        self.previous_route = previous_route_after(self.route, self.previous_route);
        self.route = route;
        if !route.shows_home_sidebar() {
            self.region = ShellRegion::Main;
        }
        if self.current_route_view().is_none() {
            let shell = cx.weak_entity();
            let window = self.window;
            cx.defer(move |cx| {
                let Some(shell) = shell.upgrade() else {
                    return;
                };
                if let Err(error) = window.update(cx, |_, window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.ensure_route_view(window, cx);
                        cx.notify();
                    });
                }) {
                    logging::debug!(reason = ?error, "route view window unavailable");
                }
            });
        }
        cx.notify();
    }

    pub fn navigate_back(&mut self, cx: &mut Context<Self>) {
        let has_project = self.app_state.read(cx).project().is_some();
        self.navigate(back_target(self.previous_route, has_project), cx);
    }

    pub fn current_route(&self) -> Route {
        self.route
    }

    pub fn workspace(&self) -> Option<&Entity<WorkspaceShell>> {
        self.workspace.as_ref()
    }

    pub fn sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.sidebar_collapsed == collapsed {
            return;
        }
        self.sidebar_collapsed = collapsed;
        if !self.window_narrow {
            self.sidebar_expanded = !collapsed;
            self.sidebar_user_set = true;
            let path = SIDEBAR_COLLAPSED_SETTING
                .iter()
                .map(|key| (*key).to_owned())
                .collect();
            self.prefs.update(cx, |prefs, cx| {
                prefs.set_setting(path, serde_json::Value::Bool(collapsed), cx);
            });
        }
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.set_sidebar_collapsed(!self.sidebar_collapsed, cx);
    }

    fn load_sidebar_preference(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let settings = match handle.settings().await {
                Ok(settings) => settings,
                Err(error) => {
                    logging::warn!(reason = %error.code(), "sidebar preference unavailable");
                    return;
                }
            };
            let collapsed = settings
                .value("settings")
                .and_then(|value| value.get("ui"))
                .and_then(|value| value.get("sidebar_collapsed"))
                .and_then(serde_json::Value::as_bool);
            let Some(collapsed) = collapsed else {
                return;
            };
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |shell, cx| {
                if shell.sidebar_user_set {
                    return;
                }
                shell.sidebar_expanded = !collapsed;
                if !shell.window_narrow {
                    shell.sidebar_collapsed = collapsed;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_reduce_motion_preference(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let settings = match handle.settings().await {
                Ok(settings) => settings,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "reduce motion preference unavailable"
                    );
                    return;
                }
            };
            let stored = settings
                .value("settings")
                .and_then(|value| value.get(REDUCE_MOTION_SETTING[1]))
                .and_then(|value| value.get(REDUCE_MOTION_SETTING[2]))
                .and_then(serde_json::Value::as_str);
            let preference = stored_reduce_motion(stored);
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |shell, cx| {
                if shell.reduce_motion_hydrated || shell.prefs.read(cx).reduce_motion_modified() {
                    return;
                }
                shell.reduce_motion_hydrated = true;
                set_reduce_motion_preference(preference, cx);
            });
        })
        .detach();
    }

    fn cycle_region(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == Route::Workspace
            && let Some(workspace) = self.workspace.clone()
        {
            workspace.update(cx, |workspace, cx| {
                workspace.cycle_region(forward, window, cx)
            });
            return;
        }
        let region = adjacent_region(self.region, forward, self.route.shows_home_sidebar());
        if region == self.region {
            return;
        }
        self.region = region;
        match region {
            ShellRegion::Sidebar => {
                let rail_tasks =
                    self.sidebar_collapsed && !self.app_state.read(cx).tasks().is_empty();
                if rail_tasks {
                    let focus = self.tasks_rail.read(cx).focus_handle().clone();
                    focus.focus(window, cx);
                } else {
                    self.sidebar_focus.focus(window, cx);
                }
            }
            ShellRegion::Main => self.main_focus.focus(window, cx),
        }
        cx.notify();
    }

    fn set_region(&mut self, region: ShellRegion, cx: &mut Context<Self>) {
        if self.region == region {
            return;
        }
        self.region = region;
        cx.notify();
    }

    fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.palette
            .update(cx, |palette, cx| palette.open(mode, window, cx));
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.navigate(Route::Settings(self.last_settings_section), cx);
    }

    fn open_plugin_settings(&mut self, id: app::PluginId, cx: &mut Context<Self>) {
        self.pending_plugin_settings = Some(id);
        if self.route == Route::Settings(SettingsSection::Plugins) {
            self.schedule_pending_plugin_settings(cx);
            cx.notify();
            return;
        }
        self.navigate(Route::Settings(SettingsSection::Plugins), cx);
        if self.settings.is_some() {
            self.schedule_pending_plugin_settings(cx);
        }
    }

    fn schedule_pending_plugin_settings(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let Some(id) = self.pending_plugin_settings.take() else {
            return;
        };
        let restore = settings.read(cx).page_focus();
        let window = self.window;
        cx.defer(move |cx| {
            if let Err(error) = window.update(cx, |_, window, cx| {
                settings.update(cx, |settings, cx| {
                    settings.open_plugin_settings(id, restore, window, cx);
                });
            }) {
                logging::debug!(reason = ?error, "plugin settings window unavailable");
            }
        });
    }

    pub fn snapshot_open_plugin_settings(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.navigate(Route::Settings(SettingsSection::Plugins), cx);
        self.ensure_route_view(window, cx);
        match self.settings.as_ref() {
            Some(settings) => settings.update(cx, |settings, cx| {
                settings.snapshot_open_plugin_settings(id, window, cx)
            }),
            None => Err("settings view is unavailable".to_owned()),
        }
    }

    pub fn snapshot_open_media_add_provider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.navigate(Route::Settings(SettingsSection::MediaModels), cx);
        self.ensure_route_view(window, cx);
        match self.settings.as_ref() {
            Some(settings) => settings.update(cx, |settings, cx| {
                settings.snapshot_open_media_add_provider(window, cx)
            }),
            None => Err("settings view is unavailable".to_owned()),
        }
    }

    pub fn snapshot_media_add_provider_ready(&self, cx: &App) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.read(cx).snapshot_media_add_provider_ready(cx))
    }

    pub fn snapshot_set_plugin_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.as_ref() {
            settings.update(cx, |settings, cx| {
                settings.snapshot_set_plugin_busy(busy, cx);
            });
        }
    }

    pub fn snapshot_close_plugin_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.as_ref() {
            settings.update(cx, |settings, cx| {
                settings.snapshot_close_plugin_settings(window, cx);
            });
        }
    }

    pub fn snapshot_plugin_settings_ready(&self, cx: &App) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.read(cx).snapshot_plugin_settings_ready(cx))
    }

    pub fn set_snapshot_plugin_install_path(&mut self, path: PathBuf) {
        self.snapshot_plugin_install_path = Some(path);
    }

    pub fn snapshot_resync(&mut self, cx: &mut Context<Self>) {
        self.app_state.update(cx, |state, cx| state.resync(cx));
    }

    pub fn snapshot_palette_files_ready(&self, cx: &App) -> bool {
        self.palette.read(cx).snapshot_files_ready()
    }

    pub fn snapshot_set_log_row_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.as_ref() {
            settings.update(cx, |settings, cx| {
                settings.snapshot_set_log_row_expanded(expanded, cx);
            });
        }
    }

    pub fn snapshot_open_overlay(
        &mut self,
        overlay: SnapshotOverlay,
        file_path: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.navigate(overlay.route(), cx);
        self.ensure_route_view(window, cx);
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
            SnapshotOverlay::ProjectsDelete => match self.projects.as_ref() {
                Some(projects) => {
                    projects.update(cx, |projects, cx| projects.snapshot_open_delete(window, cx))
                }
                None => Err("projects view is unavailable".to_owned()),
            },
            SnapshotOverlay::LegacyMigration => {
                let inspection =
                    app::LegacyProjectInspection::new(PathBuf::from("legacy-project"), 2);
                show_legacy_migration_dialog(
                    self.app_state.clone(),
                    inspection,
                    Rc::new(|_: &mut Window, _: &mut App| {}),
                    window,
                    cx,
                );
                Ok(())
            }
            SnapshotOverlay::LegacyMigrationResult => {
                let outcome = app::LegacyMigrationOutcome::new(
                    PathBuf::from("migrated-project"),
                    "Migrated project".to_owned(),
                    app::RunOutcome::Completed,
                    Some(
                        "Migrated 1 canvas, 1 entity, 1 generation node, 1 doc and 1 media file. The edge whose data meaning could not be restored is reported for the user."
                            .to_owned(),
                    ),
                    app::LegacyMigrationValidation::new(Vec::new(), Vec::new()),
                )
                .with_adoptions(vec![
                    app::LegacyMigrationAdoption::new(
                        "rainy-night-inn".to_owned(),
                        "media/imports/rainy-night-inn.png".to_owned(),
                        app::LegacyMigrationOutput::Media,
                    ),
                    app::LegacyMigrationAdoption::new(
                        "opening".to_owned(),
                        "media/imports/opening.md".to_owned(),
                        app::LegacyMigrationOutput::Text,
                    ),
                ]);
                show_legacy_migration_result_dialog(self.app_state.clone(), outcome, window, cx);
                Ok(())
            }
            SnapshotOverlay::WorkspaceFileRename
            | SnapshotOverlay::WorkspaceFileDeleteConfirm
            | SnapshotOverlay::WorkspaceFilesDeleteConfirm => {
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
            SnapshotOverlay::PluginPermission
            | SnapshotOverlay::PluginUninstall
            | SnapshotOverlay::PluginDeleteData => {
                let install_path = self.snapshot_plugin_install_path.clone();
                match self.plugins.as_ref() {
                    Some(plugins) => plugins.update(cx, |plugins, cx| match overlay {
                        SnapshotOverlay::PluginPermission => {
                            if let Some(path) = install_path {
                                plugins.snapshot_open_install_from(path, window, cx)
                            } else {
                                plugins.snapshot_open_install(window, cx)
                            }
                        }
                        SnapshotOverlay::PluginUninstall => {
                            plugins.snapshot_open_uninstall(window, cx)
                        }
                        SnapshotOverlay::PluginDeleteData => {
                            plugins.snapshot_open_delete_data(window, cx)
                        }
                        _ => Err(format!("{} is not a plugin page overlay", overlay.slug())),
                    }),
                    None => Err("plugins view is unavailable".to_owned()),
                }
            }
            SnapshotOverlay::PluginActionPermission => {
                let Some(workspace) = self.workspace.as_ref() else {
                    return Err("workspace view is unavailable".to_owned());
                };
                workspace.update(cx, |workspace, cx| {
                    let Some(panel) = workspace.semantic_canvas_panel().cloned() else {
                        return Err("semantic canvas is unavailable".to_owned());
                    };
                    panel.update(cx, |panel, cx| {
                        panel.snapshot_open_plugin_action(window, cx)
                    })
                })
            }
            SnapshotOverlay::AssistantPluginToolApproval => {
                let Some(workspace) = self.workspace.as_ref() else {
                    return Err("workspace view is unavailable".to_owned());
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.snapshot_open_plugin_tool_approval(window, cx)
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
            | SnapshotOverlay::CanvasPluginNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu => {
                Err(format!("{} opens through window input", overlay.slug()))
            }
            SnapshotOverlay::MediaViewer
            | SnapshotOverlay::MediaViewerCompare
            | SnapshotOverlay::TaskCenter
            | SnapshotOverlay::WorkspaceVersionHistory
            | SnapshotOverlay::WorkspaceTrash => Err(format!(
                "{} opens through the snapshot harness",
                overlay.slug()
            )),
        }
    }

    fn pick_project_directory(&mut self, cx: &mut Context<Self>) {
        let prompt = t!("projects.action.open").into_owned();
        cx.spawn(async move |this, cx| {
            let folder = match pick_folder(SharedString::from(prompt), cx).await {
                FolderPick::Selected(folder) => folder,
                FolderPick::Cancelled => return,
                FolderPick::Failed => {
                    surface_picker_failure(cx);
                    return;
                }
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |shell, cx| shell.open_project_directory(folder, cx));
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
            let report =
                error_copy_report(&localized.message, &localized.code, &localized.error_id);
            let error_id = t!("shell.error.id", id = localized.error_id.clone()).into_owned();
            window.open_app_dialog(cx, move |_, cx| {
                let dismiss_errors = errors.clone();
                AppDialog::new(SharedString::from(format!("error-{key}")))
                    .variant(DialogVariant::Confirm)
                    .title(localized.message.clone())
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(cx.global::<AppTheme>().style.space.control_gap)
                            .child(
                                typography(
                                    Label::new(error_id.clone()),
                                    TypographyRole::Body,
                                    control_size(cx),
                                    cx,
                                )
                                .text_color(cx.global::<AppTheme>().colors.text.secondary),
                            )
                            .child(error_copy_button(
                                format!("error-copy-{key}"),
                                report.clone(),
                            )),
                    )
                    .actions(DialogActions::new().cancel(t!("shell.action.close").into_owned()))
                    .on_cancel(move |_, _, cx| {
                        dismiss_errors.update(cx, |errors, cx| {
                            errors.dismiss_key(key, cx);
                        });
                    })
            });
            return;
        }
        match item.channel() {
            ErrorChannel::Banner | ErrorChannel::InlineAlert => {
                cx.notify();
                return;
            }
            ErrorChannel::Toast => {}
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
        let report = error_copy_report(&details.message, &details.code, &details.error_id);
        let errors = self.errors.clone();
        let shell = cx.weak_entity();
        let action = item.action;
        let handler = item.handler.clone();
        let mut toast = Toast::error(title)
            .id1::<ErrorCenter>(ElementId::from(key as usize))
            .autohide(false)
            .content(move |cx| {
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
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(cx.global::<AppTheme>().style.space.control_gap)
                            .child(
                                typography(
                                    Label::new(t!("shell.error.id", id = details.error_id.clone())),
                                    TypographyRole::Caption,
                                    ControlSize::Small,
                                    cx,
                                )
                                .min_w_0()
                                .truncate()
                                .text_color(cx.global::<AppTheme>().colors.text.muted),
                            )
                            .child(div().flex_shrink_0().child(error_copy_button(
                                format!("error-toast-copy-{key}"),
                                report.clone(),
                            ))),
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
            toast = toast.action(label, move |_, cx| match (&handler, action) {
                (Some(handler), _) => handler.run(cx),
                (None, Some(ErrorRecoveryAction::OpenSettings)) => {
                    if let Some(shell) = shell.upgrade() {
                        shell.update(cx, |shell, cx| shell.open_settings(cx));
                    }
                }
                (None, _) => {}
            });
        }
        toast.push(window, cx);
    }

    fn error_banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shell = cx.weak_entity();
        self.errors
            .read(cx)
            .items()
            .iter()
            .filter(|item| !item.blocking)
            .filter(|item| item.channel() != ErrorChannel::Toast)
            .map(|item| {
                let localized = crate::i18n::localize_error(&item.error);
                let key = item.key;
                let dismissible = item.channel() == ErrorChannel::InlineAlert;
                let tone = match item.channel() {
                    ErrorChannel::Banner => StatusTone::Danger,
                    ErrorChannel::InlineAlert | ErrorChannel::Toast => StatusTone::Warning,
                };
                let title = if item.count > 1 {
                    t!(
                        "shell.error.repeated",
                        message = localized.message,
                        count = item.count
                    )
                    .into_owned()
                } else {
                    localized.message
                };
                let shell = shell.clone();
                InlineAlert::new(("error-banner", key), title)
                    .tone(tone)
                    .when_some(localized.external_quote, |alert, quote| alert.detail(quote))
                    .dismissible(dismissible)
                    .on_close(move |_, _, cx| {
                        if let Some(shell) = shell.upgrade() {
                            let errors = shell.read(cx).errors.clone();
                            errors.update(cx, |errors, cx| errors.dismiss_key(key, cx));
                            shell.update(cx, |_, cx| cx.notify());
                        }
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn current_route_view(&self) -> Option<AnyView> {
        match self.route {
            Route::Home => self.home.clone().map(Into::into),
            Route::Projects => self.projects.clone().map(Into::into),
            Route::Assets => self.assets.clone().map(Into::into),
            Route::Plugins => self.plugins.clone().map(Into::into),
            Route::Previz => self.previz.clone().map(Into::into),
            Route::Welcome => self.welcome.clone().map(Into::into),
            Route::Workspace => self.workspace.clone().map(Into::into),
            Route::Settings(_) => self.settings.clone().map(Into::into),
        }
    }

    fn ensure_route_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        let subscriptions = &mut self._subscriptions;
        let skip_reveal = self.route_transition == RouteTransitionDirection::Backward;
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
                |window, cx| {
                    cx.new(|cx| {
                        let mut view = ProjectsView::new(app_state, prefs, window, cx);
                        if skip_reveal {
                            view.skip_reveal(cx);
                        }
                        view
                    })
                },
            )
            .into(),
            Route::Assets => {
                ensure_view(&mut self.assets, subscriptions, window, cx, |window, cx| {
                    cx.new(|cx| {
                        let mut view = AssetLibraryView::new_page(app_state, prefs, window, cx);
                        if skip_reveal {
                            view.skip_reveal(cx);
                        }
                        view
                    })
                })
                .into()
            }
            Route::Plugins => {
                let created = self.plugins.is_none();
                let plugins = ensure_view(
                    &mut self.plugins,
                    subscriptions,
                    window,
                    cx,
                    |window, cx| {
                        cx.new(|cx| {
                            let mut view = PluginsView::new(app_state, window, cx);
                            if skip_reveal {
                                view.skip_reveal(cx);
                            }
                            view
                        })
                    },
                );
                if created {
                    let plugin_subscription =
                        cx.subscribe(&plugins, |this, _, event: &OpenPluginSettings, cx| {
                            this.open_plugin_settings(event.0.clone(), cx);
                        });
                    subscriptions.push(plugin_subscription);
                }
                plugins.into()
            }
            Route::Previz => ensure_view(
                &mut self.previz,
                subscriptions,
                window,
                cx,
                |window, cx| cx.new(|cx| PrevizHomeView::new(app_state, window, cx)),
            )
            .into(),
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
                if let Some(id) = self.pending_plugin_settings.take() {
                    let restore = settings.read(cx).page_focus();
                    let settings = settings.clone();
                    window.defer(cx, move |window, cx| {
                        settings.update(cx, |settings, cx| {
                            settings.open_plugin_settings(id, restore, window, cx);
                        });
                    });
                }
                settings.into()
            }
        }
    }

    fn sidebar_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.sidebar_collapsed;
        let collapse_label = if collapsed {
            t!("shell.sidebar.expand").into_owned()
        } else {
            t!("shell.sidebar.collapse").into_owned()
        };
        let search_label = t!("shell.sidebar.search").into_owned();
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let shortcut = search_shortcut_label();
        let search_tooltip = if collapsed {
            format!("{search_label} {shortcut}")
        } else {
            search_label.clone()
        };
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .when(collapsed, |row| row.justify_center())
                    .when(!collapsed, |row| {
                        row.child(brand_header(collapsed, window, cx))
                    })
                    .child(
                        IconButton::new(
                            "sidebar-toggle",
                            Icon::new(if collapsed {
                                IconName::PanelLeftOpen
                            } else {
                                IconName::PanelLeftClose
                            }),
                            collapse_label,
                        )
                        .shortcut(&ToggleSidebar)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    ),
            )
            .child(
                Button::new("sidebar-search")
                    .w_full()
                    .min_w_0()
                    .h(metrics.input_height)
                    .px(theme.style.space.control_padding_x)
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .cursor_default()
                    .accessibility_label(search_label.clone())
                    .tooltip(search_tooltip)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette(PaletteMode::All, window, cx);
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .items_center()
                            .when(collapsed, |row| row.justify_center())
                            .child(
                                Icon::new(concept(Concept::Search))
                                    .with_size(ControlSize::Size(metrics.icon))
                                    .text_color(theme.colors.text.muted),
                            )
                            .when(!collapsed, |row| {
                                row.child(
                                    typography(
                                        div().flex_1().min_w_0().truncate(),
                                        TypographyRole::Control,
                                        size,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(search_label.clone()),
                                )
                                .child(Kbd::label(shortcut))
                            }),
                    ),
            )
    }

    fn sidebar_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let collapsed = self.sidebar_collapsed;
        let settings_label = t!("shell.sidebar.settings").into_owned();
        let name = t!("shell.sidebar.local_workspace").into_owned();
        let avatar_name = match name.chars().next() {
            Some(first) if !first.is_ascii() => first.to_string(),
            _ => name.clone(),
        };
        let has_tasks = !self.app_state.read(cx).tasks().is_empty();
        let task_center = if collapsed {
            self.tasks_rail.clone()
        } else {
            self.tasks.clone()
        };
        v_flex()
            .w_full()
            .gap_2()
            .items_start()
            .when(has_tasks, move |footer| footer.child(task_center))
            .when(!collapsed, |footer| footer.child(self.mini_player.clone()))
            .child(
                h_flex()
                    .id("sidebar-workspace-row")
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .border_t(
                        theme
                            .style
                            .border
                            .divider_width
                            .max(theme.style.border.width),
                    )
                    .border_color(theme.colors.border.subtle)
                    .pt(theme.style.space.panel_padding)
                    .when(collapsed, |row| row.flex_col().justify_center())
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(Avatar::new().name(avatar_name).small())
                            .when(!collapsed, |row| {
                                row.child(
                                    typography(
                                        div().min_w_0().truncate(),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )
                                    .child(name),
                                )
                            }),
                    )
                    .child(
                        IconButton::new(
                            "sidebar-settings",
                            Icon::new(concept(Concept::Settings)),
                            settings_label,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                    )
                    .test_support(),
            )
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
            (Route::Home, "shell.sidebar.home", Concept::Home, None),
            (
                Route::Projects,
                "shell.sidebar.projects",
                Concept::Projects,
                Some(project_count),
            ),
            (
                Route::Assets,
                "shell.sidebar.assets",
                Concept::AssetLibrary,
                None,
            ),
            (
                Route::Plugins,
                "shell.sidebar.plugins",
                Concept::Plugins,
                None,
            ),
            (Route::Previz, "shell.sidebar.previz", Concept::Scene, None),
        ];
        let mut navigation = NavSection::new("home-nav");
        for (route, label, icon, count) in nav_items {
            let item = NavItem::new(
                SharedString::from(format!("nav-{label}")),
                concept(icon),
                t!(label).into_owned(),
            )
            .selected(current == route || (route == Route::Home && current == Route::Welcome))
            .when_some(count, |item, count| item.count(count))
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(route, cx)));
            navigation = navigation.item(item);
        }
        let mut sidebar = AppSidebar::new("home-sidebar")
            .collapsed(collapsed)
            .region_focused(self.region == ShellRegion::Sidebar)
            .header(self.sidebar_header(window, cx))
            .section(navigation);
        if !recent.is_empty() {
            let mut section = NavSection::new("home-recent")
                .title(t!("shell.sidebar.recent").into_owned())
                .hide_when_collapsed(true);
            for (name, directory) in recent {
                let item = NavItem::new(
                    SharedString::from(format!("recent-{}", directory.display())),
                    concept(Concept::Folder),
                    name,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_project_directory(directory.clone(), cx);
                }));
                section = section.item(item);
            }
            sidebar = sidebar.section(section);
        }
        sidebar.footer(self.sidebar_footer(cx))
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
    on_shell_action::<ToggleSidebar>(shell.clone(), window, cx, |shell, _, cx| {
        shell.toggle_sidebar(cx);
    });
    on_shell_action::<CycleRegionForward>(shell.clone(), window, cx, |shell, window, cx| {
        shell.cycle_region(true, window, cx);
    });
    on_shell_action::<CycleRegionBackward>(shell.clone(), window, cx, |shell, window, cx| {
        shell.cycle_region(false, window, cx);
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
        let theme = cx.global::<AppTheme>().clone();
        let route_view = self.current_route_view();
        let error_banners = self.error_banners(cx);
        let shows_sidebar = self.route.shows_home_sidebar();
        let overlay_sidebar = shows_sidebar && self.window_narrow && !self.sidebar_collapsed;
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .track_focus(&self.main_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.set_region(ShellRegion::Main, cx);
                    if overlay_sidebar && !this.sidebar_collapsed {
                        this.sidebar_collapsed = true;
                        cx.notify();
                    }
                }),
            )
            .children(error_banners)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .children(route_view.map(|view| {
                        content_transition(
                            div()
                                .size_full()
                                .child(view.cached(StyleRefinement::default().size_full())),
                            "shell-route-enter",
                            self.route_generation,
                            self.route_transition,
                            window,
                            cx,
                        )
                    })),
            );
        let mut shell = h_flex()
            .items_stretch()
            .size_full()
            .bg(theme.colors.surface.canvas)
            .text_color(theme.colors.text.primary);
        if shows_sidebar && !overlay_sidebar {
            shell = shell.child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .track_focus(&self.sidebar_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.set_region(ShellRegion::Sidebar, cx);
                        }),
                    )
                    .child(self.sidebar(window, cx)),
            );
        }
        shell = shell.child(content);
        let mut root = div().relative().size_full().child(shell);
        if overlay_sidebar {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .occlude()
                    .shadow(theme.floating_shadow(Elevation::Popover))
                    .track_focus(&self.sidebar_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.set_region(ShellRegion::Sidebar, cx);
                        }),
                    )
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key != "escape" {
                            return;
                        }
                        this.sidebar_collapsed = true;
                        this.set_region(ShellRegion::Main, cx);
                        this.main_focus.focus(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .child(self.sidebar(window, cx)),
            );
        }
        root.child(self.palette.clone())
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use app::test_support::TestAppHarness;
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, TestAppContext, WindowAppearance};
    use theme::{ResolvedMode, ThemePreference, ThemeRegistry};

    use super::{
        AppShell, Route, RouteTransitionDirection, SettingsSection, ShellRegion, adjacent_region,
        back_target, error_copy_report, previous_route_after, resolved_mode,
        route_transition_direction, search_shortcut_label,
    };
    use crate::state::{AppState, ErrorCenter, UiPreferences};

    #[test]
    fn error_copy_report_puts_message_code_and_id_on_separate_lines() {
        assert_eq!(
            error_copy_report(
                "Project cannot be opened",
                "app.project_not_empty",
                "err_7f3a"
            ),
            "Project cannot be opened\napp.project_not_empty\nerr_7f3a"
        );
    }

    #[test]
    fn route_transition_direction_classifies_sibling_and_hierarchy() {
        let settings = Route::Settings(SettingsSection::General);
        use RouteTransitionDirection::{Backward, Forward, Sibling};
        for (from, to, expected) in [
            (Route::Projects, Route::Assets, Sibling),
            (Route::Home, Route::Workspace, Forward),
            (Route::Home, Route::Welcome, Forward),
            (Route::Welcome, Route::Home, Backward),
            (Route::Welcome, Route::Workspace, Sibling),
            (Route::Plugins, settings, Forward),
            (Route::Workspace, Route::Projects, Backward),
            (settings, Route::Home, Backward),
            (
                settings,
                Route::Settings(SettingsSection::Appearance),
                Sibling,
            ),
        ] {
            assert_eq!(route_transition_direction(from, to), expected);
        }
    }

    #[gpui_kit::test]
    fn navigation_advances_the_generation_only_when_the_route_changes(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let mut shell = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            let errors = cx.new(ErrorCenter::new);
            ErrorCenter::install_global(errors.clone(), cx);
            let view = cx.new(|cx| AppShell::new(state, prefs, errors, None, None, window, cx));
            shell = Some(view.clone());
            Root::new(view, window, cx)
        });
        let shell = shell.expect("shell view");
        window.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                assert_eq!(shell.route_generation, 0);
                let initial = shell.current_route();
                shell.navigate(initial, cx);
                assert_eq!(shell.route_generation, 0);
                shell.navigate(Route::Projects, cx);
                assert_eq!(shell.route_generation, 1);
                shell.navigate(Route::Projects, cx);
                assert_eq!(shell.route_generation, 1);
                shell.navigate(Route::Settings(SettingsSection::General), cx);
                assert_eq!(shell.route_generation, 2);
                assert_eq!(shell.route_transition, RouteTransitionDirection::Forward);
                shell.navigate(Route::Home, cx);
                shell.set_region(ShellRegion::Sidebar, cx);
                shell.navigate(Route::Welcome, cx);
                assert_eq!(shell.region, ShellRegion::Main);
                shell.cycle_region(true, window, cx);
                assert_eq!(shell.region, ShellRegion::Main);
                shell.cycle_region(false, window, cx);
                assert_eq!(shell.region, ShellRegion::Main);
            });
        });
        assert!(runtime.block_on(harness.shutdown()).is_ok());
    }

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
    fn home_sidebar_visibility_covers_every_route() {
        for route in [
            Route::Home,
            Route::Projects,
            Route::Assets,
            Route::Plugins,
            Route::Previz,
        ] {
            assert!(route.shows_home_sidebar(), "{route:?}");
        }
        for route in std::iter::once(Route::Welcome)
            .chain(std::iter::once(Route::Workspace))
            .chain(SettingsSection::ALL.into_iter().map(Route::Settings))
        {
            assert!(!route.shows_home_sidebar(), "{route:?}");
        }
    }

    #[test]
    fn search_shortcut_label_matches_the_platform() {
        let expected = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };
        assert_eq!(search_shortcut_label(), expected);
    }

    #[test]
    fn welcome_region_navigation_stays_in_the_main_area() {
        let has_sidebar = Route::Welcome.shows_home_sidebar();
        assert!(!has_sidebar);
        assert_eq!(
            adjacent_region(ShellRegion::Sidebar, true, has_sidebar),
            ShellRegion::Main
        );
        assert_eq!(
            adjacent_region(ShellRegion::Main, true, has_sidebar),
            ShellRegion::Main
        );
        assert_eq!(
            adjacent_region(ShellRegion::Main, false, has_sidebar),
            ShellRegion::Main
        );
    }

    #[test]
    fn region_cycling_toggles_sidebar_and_main() {
        assert_eq!(
            adjacent_region(ShellRegion::Sidebar, true, true),
            ShellRegion::Main
        );
        assert_eq!(
            adjacent_region(ShellRegion::Main, true, true),
            ShellRegion::Sidebar
        );
        assert_eq!(
            adjacent_region(ShellRegion::Sidebar, false, true),
            ShellRegion::Main
        );
    }

    #[test]
    fn region_cycling_stays_in_the_main_area_without_a_sidebar() {
        assert_eq!(
            adjacent_region(ShellRegion::Sidebar, true, false),
            ShellRegion::Main
        );
        assert_eq!(
            adjacent_region(ShellRegion::Main, false, false),
            ShellRegion::Main
        );
    }
}
