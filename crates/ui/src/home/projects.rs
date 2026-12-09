use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::home::new_project::{pick_and_open_project, show_new_project_dialog};
use crate::shell::root::{Navigate, Route, control_size};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const PAGE_SIZE: usize = 12;
const GRID_VIEW: &str = "grid";
const LIST_VIEW: &str = "list";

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
        let subscriptions = vec![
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
            new_project_dialog: None,
            _subscriptions: subscriptions,
        };
        view.rearrange(cx);
        view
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
        window.open_dialog(cx, move |dialog, _, cx| {
            let input = input.clone();
            let name_missing = name_missing.clone();
            let directory = directory.clone();
            let handle = handle.clone();
            dialog
                .title(t!("projects.rename.title"))
                .child(v_flex().gap_1().child(Input::new(&input)).when(
                    *name_missing.read(cx),
                    |field| {
                        field.child(
                            Label::new(t!("projects.rename.empty"))
                                .text_xs()
                                .text_color(cx.theme().danger),
                        )
                    },
                ))
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("rename-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("projects.rename.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("rename-save")
                                .primary()
                                .with_size(control_size(cx))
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
                                                ErrorCenter::report("projects.rename", error, cx)
                                            });
                                        }
                                    })
                                    .detach();
                                    window.close_dialog(cx);
                                }),
                        ),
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
        Button::new(SharedString::from(format!(
            "project-menu-{}",
            project.directory().display()
        )))
        .ghost()
        .with_size(control_size(cx))
        .icon(Icon::new(IconName::Ellipsis))
        .accessibility_label(label.clone())
        .tooltip(label)
        .dropdown_menu(move |menu, _, _| {
            let item = |label: SharedString, action: ProjectAction| {
                let view = view.clone();
                let project = project.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.run_action(action, project.clone(), window, cx);
                        });
                    }
                })
            };
            menu.item(item(t!("projects.action.open").into(), ProjectAction::Open))
                .item(item(
                    t!("projects.action.rename").into(),
                    ProjectAction::Rename,
                ))
                .item(item(
                    t!("projects.action.export").into(),
                    ProjectAction::Export,
                ))
                .item(item(
                    t!("projects.action.reveal").into(),
                    ProjectAction::Reveal,
                ))
                .item(item(
                    t!("projects.action.relocate").into(),
                    ProjectAction::Relocate,
                ))
                .separator()
                .item(
                    item(t!("projects.action.remove").into(), ProjectAction::Remove)
                        .disabled(is_current),
                )
        })
    }

    fn primary_action(
        &self,
        project: &app::ProjectSummary,
        missing: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let action = if missing {
            ProjectAction::Relocate
        } else {
            ProjectAction::Open
        };
        let project = project.clone();
        Button::new(SharedString::from(format!(
            "project-primary-{}",
            project.directory().display()
        )))
        .with_size(control_size(cx))
        .map(|button| match action {
            ProjectAction::Relocate => button.primary().label(t!("projects.action.relocate")),
            ProjectAction::Open
            | ProjectAction::Rename
            | ProjectAction::Export
            | ProjectAction::Reveal
            | ProjectAction::Remove => button.outline().label(t!("projects.card.open")),
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.run_action(action, project.clone(), window, cx);
        }))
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
        let card = project_card(
            project,
            details,
            is_current,
            grid,
            Some(
                self.project_menu(project, is_current, cx)
                    .into_any_element(),
            ),
            Some(self.primary_action(project, missing, cx).into_any_element()),
            cx,
        );
        if grid {
            div().w(px(240.0)).child(card).into_any_element()
        } else {
            card
        }
    }

    fn render_empty(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .py_16()
            .child(
                div()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted)
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Folder).large()),
            )
            .child(Label::new(t!("projects.empty.title")).text_lg())
            .child(
                Label::new(t!("projects.empty.body"))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(self.create_buttons("projects-empty", cx))
    }

    fn create_buttons(&self, prefix: &str, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(
                Button::new(SharedString::from(format!("{prefix}-open")))
                    .outline()
                    .with_size(control_size(cx))
                    .icon(Icon::new(IconName::FolderOpen))
                    .label(t!("projects.action.open"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        pick_and_open_project(&this.app_state, cx);
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("{prefix}-new")))
                    .primary()
                    .with_size(control_size(cx))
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
        Button::new(id)
            .ghost()
            .with_size(control_size(cx))
            .icon(Icon::new(icon))
            .selected(current == mode)
            .accessibility_label(label.clone())
            .tooltip(label)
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

pub(crate) fn project_card(
    project: &app::ProjectSummary,
    details: Option<&ProjectDetails>,
    is_current: bool,
    grid: bool,
    menu: Option<AnyElement>,
    action: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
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
    let initial = project
        .name()
        .chars()
        .next()
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_default();
    let cover = overview.and_then(|overview| overview.cover().map(Path::to_path_buf));
    let thumbnail = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .text_color(cx.theme().muted_foreground)
        .map(|thumbnail| match cover {
            Some(cover) => thumbnail.child(img(cover).size_full().object_fit(ObjectFit::Cover)),
            None => thumbnail.child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(Icon::new(IconName::Folder))
                    .when(grid, |placeholder| {
                        placeholder.child(Label::new(initial).text_lg())
                    }),
            ),
        });
    let status = h_flex()
        .gap_1()
        .when(is_current, |tags| {
            tags.child(Tag::primary().small().child(t!("projects.status.current")))
        })
        .when(missing, |tags| {
            tags.child(Tag::danger().small().child(t!("projects.status.missing")))
        });
    let name = Label::new(project.name().to_owned())
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .truncate();
    let summary = Label::new(summary)
        .text_xs()
        .text_color(if missing {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        })
        .truncate();
    let has_status = is_current || missing;
    let has_action = action.is_some();
    if grid {
        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(thumbnail.w_full().h(px(120.0)))
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .justify_between()
                    .child(v_flex().min_w_0().gap_1().child(name).child(summary))
                    .when_some(menu, |row, menu| row.child(menu)),
            )
            .when(has_status || has_action, |card| {
                card.child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(status)
                        .when_some(action, |row, action| row.child(action)),
                )
            })
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .gap_3()
            .px_3()
            .py_2()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(thumbnail.size(px(40.0)))
            .child(
                v_flex().flex_1().min_w_0().gap_1().child(name).child(
                    Label::new(project.directory().display().to_string())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate(),
                ),
            )
            .child(status)
            .child(div().w(px(180.0)).child(summary))
            .when_some(action, |row, action| row.child(action))
            .when_some(menu, |row, menu| row.child(menu))
            .into_any_element()
    }
}

fn matches_missing(details: Option<&ProjectDetails>) -> bool {
    match details {
        Some(ProjectDetails::Missing) => true,
        Some(ProjectDetails::Loading | ProjectDetails::Ready(_) | ProjectDetails::Unavailable)
        | None => false,
    }
}

fn project_summary_line(overview: &app::ProjectOverview) -> String {
    let canvases = t!("projects.card.canvases", count = overview.canvas_count()).into_owned();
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_projects = !self.app_state.read(cx).projects().is_empty();
        let total = self.arranged.len();
        let page_count = self.page_count();
        let page = self.page;
        let layout = self.prefs.read(cx).projects_view().to_owned();
        let grid = layout != LIST_VIEW;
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
            .items_center()
            .justify_between()
            .gap_4()
            .child(Label::new(t!("shell.sidebar.projects")).text_2xl())
            .when(has_projects, |header| {
                header.child(self.create_buttons("projects-toolbar", cx))
            });
        let toolbar = h_flex()
            .gap_2()
            .items_center()
            .child(
                Input::new(&self.search)
                    .with_size(control_size(cx))
                    .w(px(240.0)),
            )
            .child(
                Button::new("projects-sort")
                    .ghost()
                    .with_size(control_size(cx))
                    .label(match self.sort {
                        ProjectSort::LastOpened => t!("projects.sort.recent"),
                        ProjectSort::Name => t!("projects.sort.name"),
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sort = match this.sort {
                            ProjectSort::LastOpened => ProjectSort::Name,
                            ProjectSort::Name => ProjectSort::LastOpened,
                        };
                        this.rearrange(cx);
                    })),
            )
            .child(div().flex_1())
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
            ));
        let previous_label = t!("projects.pagination.previous");
        let next_label = t!("projects.pagination.next");
        let pagination = h_flex()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                Label::new(t!("projects.pagination.showing", count = total))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("projects-previous")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::ChevronLeft))
                            .accessibility_label(previous_label.clone())
                            .tooltip(previous_label)
                            .disabled(page == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_page(this.page.saturating_sub(1), cx);
                            })),
                    )
                    .child(Label::new(format!("{} / {}", page + 1, page_count)).text_xs())
                    .child(
                        Button::new("projects-next")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::ChevronRight))
                            .accessibility_label(next_label.clone())
                            .tooltip(next_label)
                            .disabled(page + 1 >= page_count)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_page(this.page.saturating_add(1), cx);
                            })),
                    ),
            );
        v_flex()
            .id("projects-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_4()
            .child(header)
            .map(|page_view| {
                if !has_projects {
                    page_view.child(self.render_empty(cx))
                } else if projects.is_empty() {
                    page_view.child(toolbar).child(
                        Label::new(t!("projects.search.no_results"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                } else {
                    page_view
                        .child(toolbar)
                        .child(if grid {
                            h_flex()
                                .flex_wrap()
                                .items_start()
                                .gap_4()
                                .children(projects)
                        } else {
                            v_flex().w_full().children(projects)
                        })
                        .when(page_count > 1, |page_view| page_view.child(pagination))
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{ProjectSort, arranged_project_indices};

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
