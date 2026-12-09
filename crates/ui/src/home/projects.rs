use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::check_menu_item;
use crate::design::{
    action_button, clickable, closable_dialog, dialog_footer, dialog_style, dialog_width,
    icon_button, input_style, menu_item, typography,
};
use crate::home::new_project::{pick_and_open_project, show_new_project_dialog};
use crate::i18n::localize_count;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const PAGE_SIZE: usize = 12;
const GRID_VIEW: &str = "grid";
const LIST_VIEW: &str = "list";
const PAGE_SIDE_INSET: f32 = 328.0;
const PAGE_MAX_WIDTH: f32 = 1000.0;
const GRID_CARD_MIN_WIDTH: f32 = 262.0;
const GRID_GAP: f32 = 12.0;
const CANVAS_COLUMN_MIN_WIDTH: f32 = 520.0;
const LAST_OPENED_COLUMN_MIN_WIDTH: f32 = 680.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSort {
    LastOpened,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectAction {
    Open,
    Rename,
    Export,
    Reveal,
    Relocate,
    Remove,
}

pub(crate) enum ProjectDetails {
    Loading,
    Ready(app::ProjectOverview),
    Missing,
    Unavailable,
}

pub fn arranged_project_indices<'a>(
    projects: impl IntoIterator<Item = (&'a str, &'a Path)>,
    query: &str,
    sort: ProjectSort,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut matches = projects
        .into_iter()
        .enumerate()
        .filter(|(_, (name, directory))| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || directory.to_string_lossy().to_lowercase().contains(&query)
        })
        .map(|(index, (name, _))| (index, name.to_lowercase()))
        .collect::<Vec<_>>();
    match sort {
        ProjectSort::LastOpened => {}
        ProjectSort::Name => matches.sort_by(|left, right| left.1.cmp(&right.1)),
    }
    matches.into_iter().map(|(index, _)| index).collect()
}

pub struct ProjectsView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    search: Entity<InputState>,
    sort: ProjectSort,
    page: usize,
    arranged: Vec<usize>,
    details: HashMap<PathBuf, ProjectDetails>,
    content_width: Pixels,
    new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectsView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("projects.search.placeholder").into_owned())
        });
        let bounds_subscription =
            cx.observe_window_bounds(window, |this, window, cx| this.update_layout(window, cx));
        let subscriptions = vec![
            bounds_subscription,
            cx.subscribe_in(&search, window, |this, _, event, _, cx| match event {
                InputEvent::Change => {
                    this.page = 0;
                    this.rearrange(cx);
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::ProjectsListChanged => {
                        this.details.clear();
                        this.rearrange(cx);
                    }
                    AppStateEvent::ProjectChanged => cx.notify(),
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
            ),
        ];
        let mut view = Self {
            app_state,
            prefs,
            search,
            sort: ProjectSort::LastOpened,
            page: 0,
            arranged: Vec::new(),
            details: HashMap::new(),
            content_width: px(0.),
            new_project_dialog: None,
            _subscriptions: subscriptions,
        };
        view.update_layout(window, cx);
        view.rearrange(cx);
        view
    }

    fn update_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        let content_width =
            (window.viewport_size().width - px(PAGE_SIDE_INSET)).clamp(px(0.), px(PAGE_MAX_WIDTH));
        if self.content_width != content_width {
            self.content_width = content_width;
            cx.notify();
        }
    }

    fn grid_columns(&self) -> usize {
        let width = f32::from(self.content_width);
        (((width + GRID_GAP) / (GRID_CARD_MIN_WIDTH + GRID_GAP)).floor() as usize).clamp(1, 4)
    }

    fn shows_canvases_column(&self) -> bool {
        self.content_width >= px(CANVAS_COLUMN_MIN_WIDTH)
    }

    fn shows_last_opened_column(&self) -> bool {
        self.content_width >= px(LAST_OPENED_COLUMN_MIN_WIDTH)
    }

    fn page_count(&self) -> usize {
        self.arranged.len().div_ceil(PAGE_SIZE).max(1)
    }

    fn rearrange(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        self.arranged = arranged_project_indices(
            self.app_state
                .read(cx)
                .projects()
                .iter()
                .map(|project| (project.name(), project.directory())),
            &query,
            self.sort,
        );
        self.page = self.page.min(self.page_count() - 1);
        self.load_page_details(cx);
        cx.notify();
    }

    fn set_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page.min(self.page_count() - 1);
        self.load_page_details(cx);
        cx.notify();
    }

    fn page_projects(&self, cx: &App) -> Vec<app::ProjectSummary> {
        let projects = self.app_state.read(cx).projects();
        self.arranged
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .filter_map(|index| projects.get(*index).cloned())
            .collect()
    }

    fn load_page_details(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        for project in self.page_projects(cx) {
            let directory = project.directory().to_path_buf();
            if self.details.contains_key(&directory) {
                continue;
            }
            self.details
                .insert(directory.clone(), ProjectDetails::Loading);
            let handle = handle.clone();
            cx.spawn(async move |this, cx| {
                let details = load_project_details(&handle, &directory).await;
                if let Some(this) = this.upgrade() {
                    this.update(cx, |view, cx| {
                        view.details.insert(directory, details);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn run_action(
        &mut self,
        action: ProjectAction,
        project: app::ProjectSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ProjectAction::Open => self.open_project(project.directory().to_path_buf(), cx),
            ProjectAction::Rename => self.start_rename(project, window, cx),
            ProjectAction::Export => self.export_project(project, cx),
            ProjectAction::Reveal => self.reveal_project(project, cx),
            ProjectAction::Relocate => self.relocate_project(project, cx),
            ProjectAction::Remove => self.forget_project(project, cx),
        }
    }

    fn open_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            match handle
                .open_project(app::ProjectLocation::new(directory))
                .await
            {
                Ok(_) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                    }
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.open", error, cx)),
            }
        })
        .detach();
    }

    fn relocate_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let previous = project.directory().to_path_buf();
        cx.spawn(async move |this, cx| {
            let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            let location = app::ProjectLocation::new(folder.path().to_path_buf());
            match handle.relocate_project(&previous, location).await {
                Ok(_) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                    }
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.relocate", error, cx)),
            }
        })
        .detach();
    }

    fn export_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|open| open.directory().to_path_buf());
        cx.spawn(async move |_, cx| {
            let name = app::project_export_file_name(project.name());
            let target = match handle.select_save_file(name).await {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    cx.update(|cx| ErrorCenter::report("projects.export", error, cx));
                    return;
                }
            };
            let task = if current.as_deref() == Some(project.directory()) {
                handle.export_project(target)
            } else {
                handle.export_registered_project(project.directory(), target)
            };
            let outcome = match task {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(export) => {
                    logging::info!(
                        files = export.summary().entries(),
                        "project export finished"
                    );
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.export", error, cx)),
            }
        })
        .detach();
    }

    fn forget_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle.forget_project(project.directory()).await {
                cx.update(|cx| ErrorCenter::report("projects.remove", error, cx));
            }
        })
        .detach();
    }

    fn reveal_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle.reveal_registered_project(project.directory()).await {
                cx.update(|cx| ErrorCenter::report("projects.reveal", error, cx));
            }
        })
        .detach();
    }

    fn start_rename(
        &mut self,
        project: app::ProjectSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input =
            cx.new(|cx| InputState::new(window, cx).default_value(project.name().to_owned()));
        let name_missing = cx.new(|_| false);
        let directory = project.directory().to_path_buf();
        let handle = self.app_state.read(cx).handle().clone();
        let size = cx.global::<AppTheme>().style.default_size;
        window.open_dialog(cx, move |dialog, window, cx| {
            let input = input.clone();
            let name_missing = name_missing.clone();
            let directory = directory.clone();
            let handle = handle.clone();
            let width = dialog_width(px(360.), window);
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            let invalid = *name_missing.read(cx);
            closable_dialog(
                dialog_style(dialog, width, cx)
                    .title(t!("projects.rename.title").into_owned())
                    .child(
                        v_flex()
                            .gap_1()
                            .child(input_style(
                                Input::new(&input),
                                size,
                                true,
                                focused,
                                invalid,
                                cx,
                            ))
                            .when(invalid, |field| {
                                field.child(
                                    typography(
                                        Label::new(t!("projects.rename.empty")),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(cx.global::<AppTheme>().colors.status.danger),
                                )
                            }),
                    )
                    .footer(dialog_footer(
                        DialogFooter::new()
                            .child(
                                action_button("rename-cancel", true, cx)
                                    .outline()
                                    .label(t!("projects.rename.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                action_button("rename-save", true, cx)
                                    .primary()
                                    .label(t!("projects.rename.save"))
                                    .on_click(move |_, window, cx| {
                                        let name = input.read(cx).value().trim().to_owned();
                                        if name.is_empty() {
                                            name_missing.update(cx, |missing, cx| {
                                                *missing = true;
                                                cx.notify();
                                            });
                                            window.refresh();
                                            return;
                                        }
                                        let handle = handle.clone();
                                        let directory = directory.clone();
                                        cx.spawn(async move |cx| {
                                            if let Err(error) =
                                                handle.rename_project(&directory, &name).await
                                            {
                                                cx.update(|cx| {
                                                    ErrorCenter::report(
                                                        "projects.rename",
                                                        error,
                                                        cx,
                                                    )
                                                });
                                            }
                                        })
                                        .detach();
                                        window.close_dialog(cx);
                                    }),
                            ),
                        cx,
                    )),
            )
        });
    }

    pub(crate) fn snapshot_open_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(project) = self.app_state.read(cx).projects().first().cloned() else {
            return Err("no project is registered".to_owned());
        };
        self.start_rename(project, window, cx);
        Ok(())
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = show_new_project_dialog(None, self.app_state.clone(), window, cx);
        self.new_project_dialog = Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| {
            cx.emit(event.clone());
        }));
    }

    fn project_menu(
        &self,
        project: &app::ProjectSummary,
        is_current: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let view = cx.weak_entity();
        let project = project.clone();
        let label = t!("projects.card.more");
        icon_button(
            SharedString::from(format!("project-menu-{}", project.directory().display())),
            Icon::new(IconName::Ellipsis),
            label,
            true,
            cx,
        )
        .xsmall()
        .dropdown_menu(move |menu, _, cx| {
            let item = |label: SharedString, action: ProjectAction, enabled: bool| {
                let view = view.clone();
                let project = project.clone();
                menu_item(label, enabled, cx).on_click(move |_, window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.run_action(action, project.clone(), window, cx);
                        });
                    }
                })
            };
            menu.item(item(
                t!("projects.action.open").into(),
                ProjectAction::Open,
                true,
            ))
            .item(item(
                t!("projects.action.rename").into(),
                ProjectAction::Rename,
                true,
            ))
            .item(item(
                t!("projects.action.export").into(),
                ProjectAction::Export,
                true,
            ))
            .item(item(
                t!("projects.action.reveal").into(),
                ProjectAction::Reveal,
                true,
            ))
            .item(item(
                t!("projects.action.relocate").into(),
                ProjectAction::Relocate,
                true,
            ))
            .separator()
            .item(item(
                t!("projects.action.remove").into(),
                ProjectAction::Remove,
                !is_current,
            ))
        })
    }

    fn render_project(
        &self,
        project: &app::ProjectSummary,
        is_current: bool,
        grid: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let details = self.details.get(project.directory());
        let missing = matches_missing(details);
        let action = if missing {
            ProjectAction::Relocate
        } else {
            ProjectAction::Open
        };
        let target = project.clone();
        let card = project_card(
            project,
            details,
            is_current,
            ProjectCardLayout {
                grid,
                show_canvases: self.shows_canvases_column(),
                show_last_opened: self.shows_last_opened_column(),
            },
            Some(
                self.project_menu(project, is_current, cx)
                    .into_any_element(),
            ),
            cx,
        );
        let element = project_card_button(
            format!("project-card-{}", project.directory().display()),
            project.name().to_owned(),
            grid,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.run_action(action, target.clone(), window, cx);
        }))
        .child(card);
        if grid {
            div()
                .flex_1()
                .min_w(px(262.0))
                .child(element)
                .into_any_element()
        } else {
            element.into_any_element()
        }
    }

    fn render_empty(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let size = theme.style.default_size;
        v_flex()
            .w_full()
            .h(px(402.))
            .items_center()
            .justify_center()
            .gap_3()
            .bg(colors.surface.panel)
            .border(theme.style.border.width)
            .border_color(colors.border.default)
            .rounded(theme.style.radius.lg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(40.))
                    .rounded(theme.style.radius.md)
                    .bg(colors.state.hover)
                    .text_color(colors.text.secondary)
                    .child(Icon::new(IconName::FolderOpen).small()),
            )
            .child(typography(
                Label::new(t!("projects.empty.title")),
                TypographyRole::PanelTitle,
                size,
                cx,
            ))
            .child(
                typography(
                    Label::new(t!("projects.empty.body")),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(colors.text.muted),
            )
            .child(
                action_button("projects-empty-new", true, cx)
                    .primary()
                    .icon(Icon::new(IconName::Plus))
                    .label(t!("projects.action.new"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_project(window, cx))),
            )
    }

    fn create_buttons(&self, prefix: &str, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(
                action_button(SharedString::from(format!("{prefix}-open")), true, cx)
                    .outline()
                    .icon(Icon::new(IconName::FolderOpen))
                    .label(t!("projects.action.open"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        pick_and_open_project(&this.app_state, cx);
                    })),
            )
            .child(
                action_button(SharedString::from(format!("{prefix}-new")), true, cx)
                    .primary()
                    .icon(Icon::new(IconName::Plus))
                    .label(t!("projects.action.new"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_project(window, cx))),
            )
    }

    fn view_toggle(
        &self,
        id: &'static str,
        mode: &'static str,
        current: &str,
        icon: IconName,
        label: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = &cx.global::<AppTheme>().colors;
        action_button(id, true, cx)
            .ghost()
            .icon(Icon::new(icon))
            .accessibility_label(label.clone())
            .tooltip(label)
            .selected(current == mode)
            .when(current == mode, |button| {
                button
                    .bg(colors.surface.raised)
                    .text_color(colors.text.primary)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.prefs
                    .update(cx, |prefs, cx| prefs.set_projects_view(mode, cx));
                cx.notify();
            }))
    }
}

pub(crate) async fn load_project_details(
    handle: &app::AppHandle,
    directory: &Path,
) -> ProjectDetails {
    match handle.project_overview(directory).await {
        Ok(overview) => ProjectDetails::Ready(overview),
        Err(error) if error.code().as_str() == "app.not_found" => ProjectDetails::Missing,
        Err(error) => {
            logging::warn!(error.code = %error.code(), "project overview failed");
            ProjectDetails::Unavailable
        }
    }
}

fn project_card_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    grid: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.global::<AppTheme>();
    let colors = &theme.colors;
    clickable(
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(name)
            .when(grid, |card| card.rounded(theme.style.radius.lg)),
        true,
    )
    .when(!grid, |row| {
        row.hover(move |row| row.bg(colors.state.hover))
            .active(move |row| row.bg(colors.state.pressed))
    })
    .focus_visible(|style| style.shadow(vec![project_focus_ring(colors.border.focus)]))
}

fn project_focus_ring(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ProjectCardLayout {
    pub grid: bool,
    pub show_canvases: bool,
    pub show_last_opened: bool,
}

pub(crate) fn project_card(
    project: &app::ProjectSummary,
    details: Option<&ProjectDetails>,
    is_current: bool,
    layout: ProjectCardLayout,
    menu: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let colors = &theme.colors;
    let size = theme.style.default_size;
    let missing = matches_missing(details);
    let overview = match details {
        Some(ProjectDetails::Ready(overview)) => Some(overview),
        Some(ProjectDetails::Loading | ProjectDetails::Missing | ProjectDetails::Unavailable)
        | None => None,
    };
    let summary = if missing {
        t!("projects.status.missing").into_owned()
    } else {
        overview.map(project_summary_line).unwrap_or_default()
    };
    let canvases = overview
        .map(|overview| localize_count("projects.card.canvases", overview.canvas_count()))
        .unwrap_or_default();
    let last_opened = overview
        .and_then(|overview| overview.last_opened_ms())
        .map(|opened| relative_time(opened, current_time_ms()))
        .unwrap_or_default();
    let cover = overview.and_then(|overview| overview.cover().map(Path::to_path_buf));
    let status_tag = if missing {
        Some(subtle_tag(
            t!("projects.status.missing").into_owned(),
            true,
            cx,
        ))
    } else if is_current {
        Some(subtle_tag(
            t!("projects.status.current").into_owned(),
            false,
            cx,
        ))
    } else {
        None
    };
    let name = typography(
        Label::new(project.name().to_owned()),
        TypographyRole::Navigation,
        size,
        cx,
    )
    .font_weight(FontWeight::MEDIUM)
    .truncate();
    if layout.grid {
        v_flex()
            .id(ElementId::Name(
                format!("project-card-body-{}", project.directory().display()).into(),
            ))
            .w_full()
            .bg(colors.surface.panel)
            .rounded(theme.style.radius.lg)
            .overflow_hidden()
            .hover(move |card| card.bg(colors.surface.panel.blend(colors.state.hover)))
            .active(move |card| card.bg(colors.surface.panel.blend(colors.state.pressed)))
            .child(
                div()
                    .w_full()
                    .h(px(118.0))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .bg(colors.surface.sunken)
                    .text_color(colors.text.muted)
                    .map(|thumbnail| match cover {
                        Some(cover) => thumbnail.child(
                            img(cover)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                        None => thumbnail.child(Icon::new(IconName::Folder).small()),
                    })
                    .when_some(status_tag, |thumbnail, tag| {
                        thumbnail.child(div().absolute().top(px(8.)).right(px(8.)).child(tag))
                    }),
            )
            .child(
                v_flex().w_full().gap_1().p_3().child(
                    h_flex()
                        .min_w_0()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            v_flex().min_w_0().gap_0p5().child(name).child(
                                typography(Label::new(summary), TypographyRole::Caption, size, cx)
                                    .text_color(if missing {
                                        colors.status.danger
                                    } else {
                                        colors.text.muted
                                    })
                                    .truncate(),
                            ),
                        )
                        .when_some(menu, |row, menu| row.child(menu)),
                ),
            )
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .min_w_0()
            .h(px(44.))
            .items_center()
            .gap_4()
            .px_4()
            .child(
                div().flex_1().min_w(px(160.)).child(
                    typography(
                        Label::new(project.name().to_owned()),
                        TypographyRole::Control,
                        size,
                        cx,
                    )
                    .font_weight(FontWeight::MEDIUM)
                    .truncate(),
                ),
            )
            .when(layout.show_canvases, |row| {
                row.child(
                    div().w(px(150.)).flex_shrink_0().child(
                        typography(Label::new(canvases), TypographyRole::Caption, size, cx)
                            .text_color(colors.text.secondary)
                            .truncate(),
                    ),
                )
            })
            .child(
                h_flex()
                    .w(px(140.))
                    .flex_shrink_0()
                    .when_some(status_tag, |cell, tag| cell.child(tag))
                    .when(!is_current && !missing, |cell| {
                        cell.child(
                            typography(Label::new("\u{2014}"), TypographyRole::Caption, size, cx)
                                .text_color(colors.text.muted),
                        )
                    }),
            )
            .when(layout.show_last_opened, |row| {
                row.child(
                    div().w(px(110.)).flex_shrink_0().child(
                        typography(Label::new(last_opened), TypographyRole::Caption, size, cx)
                            .text_color(colors.text.muted)
                            .truncate(),
                    ),
                )
            })
            .when_some(menu, |row, menu| row.child(menu))
            .into_any_element()
    }
}

fn subtle_tag(label: String, danger: bool, cx: &App) -> Tag {
    let theme = cx.global::<AppTheme>();
    let (background, foreground) = if danger {
        (
            theme.colors.status.danger.alpha(0.12),
            theme.colors.status.danger,
        )
    } else {
        (theme.colors.accent.subtle, theme.colors.accent.text)
    };
    Tag::custom(background, foreground, background)
        .small()
        .rounded(px(2.))
        .child(label)
}

fn matches_missing(details: Option<&ProjectDetails>) -> bool {
    match details {
        Some(ProjectDetails::Missing) => true,
        Some(ProjectDetails::Loading | ProjectDetails::Ready(_) | ProjectDetails::Unavailable)
        | None => false,
    }
}

fn project_summary_line(overview: &app::ProjectOverview) -> String {
    let canvases = localize_count("projects.card.canvases", overview.canvas_count());
    match overview.last_opened_ms() {
        Some(last_opened) => format!(
            "{canvases} · {}",
            relative_time(last_opened, current_time_ms())
        ),
        None => canvases,
    }
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

fn relative_time(then_ms: u64, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(then_ms) / 60_000;
    if minutes < 1 {
        t!("projects.time.just_now").into_owned()
    } else if minutes < 60 {
        t!("projects.time.minutes", count = minutes).into_owned()
    } else if minutes < 60 * 24 {
        t!("projects.time.hours", count = minutes / 60).into_owned()
    } else {
        t!("projects.time.days", count = minutes / (60 * 24)).into_owned()
    }
}

impl gpui_kit::EventEmitter<Navigate> for ProjectsView {}

impl Render for ProjectsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_projects = !self.app_state.read(cx).projects().is_empty();
        let total = self.arranged.len();
        let page_count = self.page_count();
        let page = self.page;
        let layout = self.prefs.read(cx).projects_view().to_owned();
        let grid = layout != LIST_VIEW;
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let projects = self
            .page_projects(cx)
            .iter()
            .map(|project| {
                let is_current = current.as_deref() == Some(project.directory());
                self.render_project(project, is_current, grid, cx)
            })
            .collect::<Vec<_>>();
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .child(typography(
                Label::new(t!("shell.sidebar.projects")),
                TypographyRole::PageTitle,
                size,
                cx,
            ))
            .child(self.create_buttons("projects-toolbar", cx));
        let search_focused = self.search.read(cx).focus_handle(cx).is_focused(window);
        let view = cx.weak_entity();
        let sort_menu = {
            let view = view.clone();
            let sort = self.sort;
            move |menu: gpui_kit::component::menu::PopupMenu,
                  _: &mut Window,
                  cx: &mut Context<gpui_kit::component::menu::PopupMenu>| {
                [
                    (ProjectSort::LastOpened, "projects.sort.recent"),
                    (ProjectSort::Name, "projects.sort.name"),
                ]
                .into_iter()
                .fold(menu, |menu, (option, key)| {
                    let view = view.clone();
                    menu.item(check_menu_item(t!(key), sort == option, None, cx).on_click(
                        move |_, _, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.sort = option;
                                    view.rearrange(cx);
                                });
                            }
                        },
                    ))
                })
            }
        };
        let show_canvases = self.shows_canvases_column();
        let show_last_opened = self.shows_last_opened_column();
        let grid_columns = self.grid_columns();
        let grid_fillers = if grid && !projects.is_empty() {
            (grid_columns - projects.len() % grid_columns) % grid_columns
        } else {
            0
        };
        let toolbar = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(
                input_style(
                    Input::new(&self.search),
                    size,
                    true,
                    search_focused,
                    false,
                    cx,
                )
                .w(px(240.0)),
            )
            .child(
                action_button("projects-sort", true, cx)
                    .outline()
                    .label(match self.sort {
                        ProjectSort::LastOpened => t!("projects.sort.recent"),
                        ProjectSort::Name => t!("projects.sort.name"),
                    })
                    .dropdown_caret(true)
                    .dropdown_menu(sort_menu),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_0p5()
                    .p_0p5()
                    .rounded(style.radius.md)
                    .bg(colors.state.hover)
                    .child(self.view_toggle(
                        "projects-grid",
                        GRID_VIEW,
                        &layout,
                        IconName::LayoutGrid,
                        t!("projects.view.grid").into(),
                        cx,
                    ))
                    .child(self.view_toggle(
                        "projects-list",
                        LIST_VIEW,
                        &layout,
                        IconName::List,
                        t!("projects.view.list").into(),
                        cx,
                    )),
            );
        let previous_label = t!("projects.pagination.previous");
        let next_label = t!("projects.pagination.next");
        let pagination = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                typography(
                    Label::new(localize_count("projects.pagination.showing", total)),
                    TypographyRole::Caption,
                    size,
                    cx,
                )
                .text_color(colors.text.muted),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        icon_button(
                            "projects-previous",
                            Icon::new(IconName::ChevronLeft),
                            previous_label.clone(),
                            page > 0,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_page(this.page.saturating_sub(1), cx);
                        })),
                    )
                    .child(
                        typography(
                            Label::new(format!("{} / {}", page + 1, page_count)),
                            TypographyRole::Metadata,
                            size,
                            cx,
                        )
                        .text_color(colors.text.muted),
                    )
                    .child(
                        icon_button(
                            "projects-next",
                            Icon::new(IconName::ChevronRight),
                            next_label.clone(),
                            page + 1 < page_count,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_page(this.page.saturating_add(1), cx);
                        })),
                    ),
            );
        let table = |rows: Vec<AnyElement>, cx: &App| {
            v_flex()
                .w_full()
                .bg(colors.surface.panel)
                .border(style.border.width)
                .border_color(colors.border.default)
                .rounded(style.radius.lg)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .h(px(36.))
                        .items_center()
                        .gap_4()
                        .px_4()
                        .bg(colors.surface.sunken)
                        .text_color(colors.text.secondary)
                        .child(div().flex_1().min_w(px(160.)).child(typography(
                            Label::new(t!("projects.table.project")),
                            TypographyRole::Eyebrow,
                            size,
                            cx,
                        )))
                        .when(show_canvases, |header| {
                            header.child(div().w(px(150.)).flex_shrink_0().child(typography(
                                Label::new(t!("projects.table.canvases")),
                                TypographyRole::Eyebrow,
                                size,
                                cx,
                            )))
                        })
                        .child(div().w(px(140.)).flex_shrink_0().child(typography(
                            Label::new(t!("projects.table.status")),
                            TypographyRole::Eyebrow,
                            size,
                            cx,
                        )))
                        .when(show_last_opened, |header| {
                            header.child(div().w(px(110.)).flex_shrink_0().child(typography(
                                Label::new(t!("projects.table.last_opened")),
                                TypographyRole::Eyebrow,
                                size,
                                cx,
                            )))
                        })
                        .child(div().w(px(24.)).flex_shrink_0()),
                )
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .w_full()
                        .when(index > 0, |row| {
                            row.border_t(style.border.divider_width)
                                .border_color(colors.border.subtle)
                        })
                        .child(row)
                }))
        };
        v_flex()
            .id("projects-page")
            .size_full()
            .overflow_y_scroll()
            .pt(px(48.))
            .px(px(48.))
            .pb(px(40.))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_MAX_WIDTH))
                    .gap(px(20.))
                    .child(header)
                    .child(toolbar)
                    .map(|page_view| {
                        if !has_projects {
                            page_view.child(self.render_empty(cx))
                        } else if projects.is_empty() {
                            page_view.child(
                                typography(
                                    Label::new(t!("projects.search.no_results")),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .text_color(colors.text.muted),
                            )
                        } else {
                            page_view
                                .child(if grid {
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_start()
                                        .gap_3()
                                        .children(projects)
                                        .children(
                                            (0..grid_fillers).map(|_| {
                                                div().flex_1().min_w(px(GRID_CARD_MIN_WIDTH))
                                            }),
                                        )
                                } else {
                                    table(projects, cx)
                                })
                                .when(page_count > 1, |page_view| page_view.child(pagination))
                        }
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;

    use gpui_kit::assets::IconName;
    use gpui_kit::component::Icon;
    use gpui_kit::component::menu::DropdownMenu;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _,
        TestAppContext, Window,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{ProjectSort, arranged_project_indices, project_card_button};
    use crate::design::{icon_button, menu_item};

    #[derive(Default)]
    struct ProjectCardActions {
        card_opens: Rc<Cell<usize>>,
        menus_opened: Rc<Cell<usize>>,
    }

    impl Render for ProjectCardActions {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let card_opens = self.card_opens.clone();
            let menus_opened = self.menus_opened.clone();
            project_card_button("test-project", "Test project", true, cx)
                .on_click(move |_, _, _| card_opens.set(card_opens.get() + 1))
                .child(
                    icon_button(
                        "test-project-more",
                        Icon::new(IconName::Ellipsis),
                        "More",
                        true,
                        cx,
                    )
                    .dropdown_menu(move |menu, _, cx| {
                        menus_opened.set(menus_opened.get() + 1);
                        menu.item(menu_item("Rename", true, cx))
                    }),
                )
        }
    }

    #[gpui_kit::test]
    fn project_card_and_more_handle_keyboard_activation_independently(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let actions = ProjectCardActions::default();
        let card_opens = actions.card_opens.clone();
        let menus_opened = actions.menus_opened.clone();
        let (_, window) = cx.add_window_view(|_, _| actions);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.press("enter", cx);
            window.press("space", cx);
            assert_eq!(card_opens.get(), 2);
            assert_eq!(menus_opened.get(), 0);

            window.focus_next(cx);
        });
        for (index, key) in ["enter", "space"].into_iter().enumerate() {
            window.update(|window, cx| window.press(key, cx));
            assert_eq!(card_opens.get(), 2);
            assert_eq!(menus_opened.get(), index + 1);
            window.update(|window, cx| window.press("escape", cx));
        }
    }

    #[test]
    fn last_opened_keeps_registry_order_and_name_sorts_case_insensitively() {
        let projects = [
            ("beta", Path::new("/work/beta")),
            ("Alpha", Path::new("/work/alpha")),
            ("gamma", Path::new("/archive/gamma")),
        ];
        assert_eq!(
            arranged_project_indices(projects, "", ProjectSort::LastOpened),
            vec![0, 1, 2]
        );
        assert_eq!(
            arranged_project_indices(projects, "", ProjectSort::Name),
            vec![1, 0, 2]
        );
        assert_eq!(
            arranged_project_indices(projects, " WORK ", ProjectSort::Name),
            vec![1, 0]
        );
    }
}
