use gpui_kit::base::Selectable;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::home::assets::AssetLibraryView;
use crate::home::home::{HomeView, TrumanMapHomeView};
use crate::home::plugins::PluginsView;
use crate::home::projects::ProjectsView;
use crate::shell::menu_and_window::{
    NewProject, OpenCommandPalette, OpenGithub, OpenSettings, QuitApplication,
};
use crate::state::{AppState, ErrorCenter, UiPreferences, WindowGeometryState};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Projects,
    Assets,
    Plugins,
    TrumanMap,
    Workspace,
    Settings(SettingsSection),
}

#[derive(Clone, Debug)]
pub struct Navigate(pub Route);

pub struct AppShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    errors: Entity<ErrorCenter>,
    route: Route,
    previous_route: Route,
    last_settings_section: SettingsSection,
    sidebar_collapsed: bool,
    palette: Entity<crate::shell::command_palette::CommandPalette>,
    single: Option<tokio::sync::mpsc::Receiver<crate::shell::single_instance::LaunchRequest>>,
    home: Entity<HomeView>,
    projects: Entity<ProjectsView>,
    assets: Entity<AssetLibraryView>,
    plugins: Entity<PluginsView>,
    truman: Entity<TrumanMapHomeView>,
    workspace: Entity<WorkspaceShell>,
    settings: Entity<crate::settings::shell_and_general::SettingsShell>,
    _palette_subscription: Option<Subscription>,
    _bounds_subscription: Option<Subscription>,
}

impl AppShell {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        errors: Entity<ErrorCenter>,
        single: Option<tokio::sync::mpsc::Receiver<crate::shell::single_instance::LaunchRequest>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let home = cx.new(|cx| HomeView::new(app_state.clone(), prefs.clone(), window, cx));
        let palette = cx.new(|cx| {
            crate::shell::command_palette::CommandPalette::new(
                app_state.clone(),
                prefs.clone(),
                window,
                cx,
            )
        });
        let projects = cx.new(|cx| ProjectsView::new(app_state.clone(), prefs.clone(), window, cx));
        let assets =
            cx.new(|cx| AssetLibraryView::new_page(app_state.clone(), prefs.clone(), window, cx));
        let plugins = cx.new(|cx| PluginsView::new(window, cx));
        let truman = cx.new(|cx| TrumanMapHomeView::new(app_state.clone(), window, cx));
        let workspace =
            cx.new(|cx| WorkspaceShell::new(app_state.clone(), prefs.clone(), window, cx));
        let settings = cx.new(|cx| {
            crate::settings::shell_and_general::SettingsShell::new(
                SettingsSection::General,
                app_state.clone(),
                prefs.clone(),
                window,
                cx,
            )
        });
        let route = if app_state.read(cx).project().is_some() {
            Route::Workspace
        } else if app_state.read(cx).projects().is_empty() {
            Route::Projects
        } else {
            Route::Home
        };
        let mut shell = Self {
            app_state,
            prefs,
            errors,
            route,
            previous_route: Route::Home,
            last_settings_section: SettingsSection::General,
            sidebar_collapsed: false,
            palette: palette.clone(),
            single,
            home,
            projects,
            assets,
            plugins,
            truman,
            workspace,
            settings,
            _palette_subscription: None,
            _bounds_subscription: None,
        };
        for _url in crate::shell::menu_and_window::drain_protocol_urls() {
            logging::debug!(
                protocol = "openflow",
                "protocol link queued before plugin assembly"
            );
            window.push_notification(t!("menu.protocol_unavailable"), cx);
        }
        let palette_subscription = cx.subscribe(&palette, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        });
        shell._palette_subscription = Some(palette_subscription);
        let close_state = shell.app_state.downgrade();
        crate::shell::menu_and_window::install_close_guard(window, close_state, cx);
        shell._bounds_subscription = Some(cx.observe_window_bounds(window, |this, window, cx| {
            let bounds = window.window_bounds().get_bounds();
            let geometry = WindowGeometryState {
                x: Some(f32::from(bounds.origin.x)),
                y: Some(f32::from(bounds.origin.y)),
                width: f32::from(bounds.size.width),
                height: f32::from(bounds.size.height),
                fullscreen: window.is_fullscreen(),
            };
            let prefs = this.prefs.clone();
            cx.spawn(async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                prefs.update(cx, |prefs, cx| prefs.set_window_geometry(geometry, cx));
            })
            .detach();
        }));
        shell.subscribe_navigation(window, cx);
        shell.subscribe_single_instance(cx);
        cx.subscribe(
            &shell.app_state,
            |_this, _, _: &crate::state::AppStateEvent, cx| {
                cx.notify();
            },
        )
        .detach();
        shell
    }

    fn subscribe_navigation(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe(&self.home, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.projects, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.assets, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.plugins, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.truman, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.workspace, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
        cx.subscribe(&self.settings, |this, _, event: &Navigate, cx| {
            this.navigate(event.0, cx);
        })
        .detach();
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
                        let handle = shell.app_state.read(cx).handle().clone();
                        cx.spawn(async move |this, cx| {
                            if handle
                                .open_project(app::ProjectLocation::new(workspace))
                                .await
                                .is_ok()
                                && let Some(this) = this.upgrade()
                            {
                                this.update(cx, |shell, cx| {
                                    shell.navigate(Route::Workspace, cx);
                                });
                            }
                        })
                        .detach();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == self.route {
            return;
        }
        if let Route::Settings(section) = route {
            self.last_settings_section = section;
            self.settings.update(cx, |settings, cx| {
                settings.select_section(section, cx);
            });
        }
        if let Route::Workspace = route {
            self.workspace.update(cx, |workspace, cx| {
                workspace.activate(cx);
            });
        }
        logging::debug!(
            from = ?self.route,
            to = ?route,
            "route changed"
        );
        self.previous_route = self.route;
        self.route = route;
        cx.notify();
    }

    pub fn current_route(&self) -> Route {
        self.route
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.sidebar_collapsed = collapsed;
        cx.notify();
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let width = if self.sidebar_collapsed { 72.0 } else { 240.0 };
        let projects = self.app_state.read(cx).projects();
        let project_count = projects.len();
        let recent = projects.iter().take(5).collect::<Vec<_>>();
        let active_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let current = self.route;
        let collapse_label = if self.sidebar_collapsed {
            t!("shell.sidebar.expand")
        } else {
            t!("shell.sidebar.collapse")
        };
        let mut sidebar = v_flex()
            .id("home-sidebar")
            .w(px(width as f32))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().tokens.sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .p_3()
            .gap_2();
        sidebar = sidebar.child(
            h_flex()
                .items_center()
                .justify_between()
                .child(
                    Label::new("Openflow")
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Button::new("sidebar-collapse")
                        .ghost()
                        .label(if self.sidebar_collapsed { "»" } else { "«" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_sidebar_collapsed(!this.sidebar_collapsed, cx);
                        }))
                        .tooltip(collapse_label.clone()),
                ),
        );
        sidebar = sidebar.child(
            Button::new("sidebar-search")
                .ghost()
                .w_full()
                .label(t!("shell.sidebar.search"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.palette.update(cx, |palette, cx| {
                        palette.open(crate::shell::command_palette::PaletteMode::All, window, cx);
                    });
                })),
        );
        let items = [
            (Route::Home, "shell.sidebar.home", None),
            (
                Route::Projects,
                "shell.sidebar.projects",
                Some(project_count),
            ),
            (Route::Assets, "shell.sidebar.assets", None),
            (Route::Plugins, "shell.sidebar.plugins", None),
            (Route::TrumanMap, "shell.sidebar.truman_map", None),
        ];
        let mut nav = v_flex().gap_1();
        for (route, label, count) in items {
            let active =
                current == route || matches!((current, route), (Route::Settings(_), _) if false);
            let label = if let Some(count) = count {
                format!("{}  {count}", t!(label))
            } else {
                t!(label).into_owned()
            };
            nav = nav.child(
                Button::new(match route {
                    Route::Home => "nav-home",
                    Route::Projects => "nav-projects",
                    Route::Assets => "nav-assets",
                    Route::Plugins => "nav-plugins",
                    Route::TrumanMap => "nav-truman",
                    _ => "nav-other",
                })
                .ghost()
                .w_full()
                .label(label)
                .when(active, |button| button.selected(true))
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(route, cx))),
            );
        }
        sidebar = sidebar.child(nav);
        if !recent.is_empty() {
            sidebar = sidebar.child(
                Label::new(t!("shell.sidebar.recent"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            );
            let mut list = v_flex().gap_1();
            for project in recent {
                let directory = project.directory().to_path_buf();
                let active = active_project.as_deref() == Some(directory.as_path());
                let id = format!("recent-{}", project.name());
                list = list.child(
                    Button::new(id)
                        .ghost()
                        .w_full()
                        .label(project.name())
                        .when(active, |button| button.selected(true))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let handle = this.app_state.read(cx).handle().clone();
                            let directory = directory.clone();
                            cx.spawn(async move |this, cx| {
                                if handle
                                    .open_project(app::ProjectLocation::new(directory))
                                    .await
                                    .is_ok()
                                    && let Some(this) = this.upgrade()
                                {
                                    this.update(cx, |shell, cx| {
                                        shell.navigate(Route::Workspace, cx)
                                    });
                                }
                            })
                            .detach();
                        })),
                );
            }
            sidebar = sidebar.child(list);
        }
        sidebar = sidebar.child(div().flex_1());
        sidebar.child(
            v_flex()
                .gap_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .pt_2()
                .child(
                    Label::new(t!("shell.sidebar.local_workspace"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    Label::new(t!("shell.sidebar.local_model_disabled"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    Button::new("sidebar-settings")
                        .ghost()
                        .label(t!("shell.sidebar.settings"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(Route::Settings(this.last_settings_section), cx);
                        })),
                ),
        )
    }

    fn content(&self, _cx: &mut Context<Self>) -> AnyElement {
        let content = match self.route {
            Route::Home => self.home.clone().into_any_element(),
            Route::Projects => self.projects.clone().into_any_element(),
            Route::Assets => self.assets.clone().into_any_element(),
            Route::Plugins => self.plugins.clone().into_any_element(),
            Route::TrumanMap => self.truman.clone().into_any_element(),
            Route::Workspace => self.workspace.clone().into_any_element(),
            Route::Settings(_) => self.settings.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .relative()
            .child(content)
            .child(self.palette.clone())
            .into_any_element()
    }
}

impl Render for AppShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let errors = self.errors.read(cx).items().to_vec();
        let mut root = h_flex()
            .items_stretch()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.content(cx)),
            )
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                this.palette.update(cx, |palette, cx| {
                    palette.open(crate::shell::command_palette::PaletteMode::All, window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.navigate(Route::Settings(this.last_settings_section), cx);
            }))
            .on_action(cx.listener(|this, _: &NewProject, window, cx| {
                crate::home::new_project::open_new_project_dialog(
                    None,
                    this.app_state.clone(),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &OpenGithub, _, cx| {
                let handle = this.app_state.read(cx).handle().clone();
                cx.spawn(async move |_this, _cx| {
                    if let Err(error) = handle
                        .open_url("https://github.com/OpenflowAI/Openflow")
                        .await
                    {
                        logging::warn!(reason = ?error, "open github failed");
                    }
                })
                .detach();
            }))
            .on_action(|_: &QuitApplication, _, cx| cx.quit());
        if let Some(item) = errors.first() {
            root = root.child(
                h_flex()
                    .absolute()
                    .bottom(px(24.0))
                    .right(px(24.0))
                    .max_w(px(420.0))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .p_3()
                    .gap_2()
                    .child(Label::new(crate::i18n::localize_error(&item.error).message))
                    .child(
                        Button::new("error-dismiss")
                            .ghost()
                            .label(t!("shell.action.close"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.errors.update(cx, |errors, cx| errors.clear(cx));
                            })),
                    ),
            );
        }
        root
    }
}

pub struct HomeShell;

impl Render for HomeShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
