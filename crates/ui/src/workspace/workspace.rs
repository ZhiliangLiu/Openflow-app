use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::agent::panel::AgentPanel;
use crate::canvas::panel::CanvasPanel;
use crate::canvas::save_status::{CanvasSaveBadgeState, canvas_save_badge};
use crate::document::panel::DocumentPanel;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, AppStateEvent, UiPreferences};
use crate::workspace::file_tree::{FileTreeEvent, LeftSidebarPanel};
use crate::workspace::search::{OpenSearchDocument, ProjectSearchPanel};
use crate::workspace::tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};

pub struct WorkspaceShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    tabs: TabStripModel,
    mode: CenterMode,
    canvas: Option<Entity<CanvasPanel>>,
    document: Option<Entity<DocumentPanel>>,
    agent: Entity<AgentPanel>,
    left: Entity<LeftSidebarPanel>,
    search: Entity<ProjectSearchPanel>,
    show_search: bool,
    error: Option<app::AppError>,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceShell {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let counters = crate::perf::counters();
        let agent = cx.new(|cx| {
            AgentPanel::new(
                app_state.clone(),
                prefs.clone(),
                counters.clone(),
                window,
                cx,
            )
        });
        let left = cx.new(|cx| LeftSidebarPanel::new(app_state.clone(), prefs.clone(), window, cx));
        let search = cx.new(|cx| ProjectSearchPanel::new(app_state.clone(), window, cx));
        let search_for_subscription = search.clone();
        let mut shell = Self {
            app_state: app_state.clone(),
            prefs,
            tabs: TabStripModel::new(),
            mode: CenterMode::Canvas,
            canvas: None,
            document: None,
            agent,
            left,
            search,
            show_search: false,
            error: None,
            _subscriptions: Vec::new(),
        };
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged
                    | AppStateEvent::SnapshotReplaced
                    | AppStateEvent::CanvasSaveStateChanged { .. }
            ) {
                this.refresh_project(cx);
            }
        });
        shell._subscriptions.push(state_subscription);
        let tree_subscription = cx.subscribe_in(
            &shell.left,
            window,
            |this, _, event: &FileTreeEvent, window, cx| match event {
                FileTreeEvent::OpenCanvas(path) => {
                    this.open_target(WorkspaceTabTarget::Canvas(path.clone()), false, window, cx)
                }
                FileTreeEvent::OpenDocument(path) => this.open_target(
                    WorkspaceTabTarget::Document(path.clone()),
                    false,
                    window,
                    cx,
                ),
            },
        );
        shell._subscriptions.push(tree_subscription);
        let search_subscription = cx.subscribe_in(
            &search_for_subscription,
            window,
            |this, _, event: &OpenSearchDocument, window, cx| {
                this.open_target(
                    WorkspaceTabTarget::Document(event.0.clone()),
                    false,
                    window,
                    cx,
                );
                this.show_search = false;
                cx.notify();
            },
        );
        shell._subscriptions.push(search_subscription);
        shell.refresh_project(cx);
        shell
    }

    fn refresh_project(&mut self, cx: &mut Context<Self>) {
        if self.app_state.read(cx).project().is_none() {
            self.canvas = None;
            self.document = None;
            self.tabs = TabStripModel::new();
            return;
        }
        if self.canvas.is_none() {
            let canvas_id = self
                .app_state
                .read(cx)
                .snapshot()
                .canvases()
                .first()
                .map(|state| *state.canvas());
            if let Some(canvas_id) = canvas_id
                && let Ok(view) = self.app_state.read(cx).handle().canvas_view(&canvas_id)
            {
                let path = view.path().clone();
                let counters = crate::perf::counters();
                self.canvas = Some(cx.new(|cx| {
                    CanvasPanel::new(
                        canvas_id,
                        self.app_state.clone(),
                        self.prefs.clone(),
                        counters,
                        cx,
                    )
                }));
                self.tabs.open_pinned(WorkspaceTabTarget::Canvas(path));
            }
        }
        cx.notify();
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.refresh_project(cx);
    }

    pub fn tabs(&self) -> &TabStripModel {
        &self.tabs
    }

    pub fn open_target(
        &mut self,
        target: WorkspaceTabTarget,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if pinned {
            self.tabs.open_pinned(target.clone());
        } else {
            self.tabs.open_preview(target.clone());
        }
        match &target {
            WorkspaceTabTarget::Canvas(path) => {
                self.mode = CenterMode::Canvas;
                self.open_canvas(path.clone(), cx);
            }
            WorkspaceTabTarget::Document(path) => {
                self.mode = CenterMode::Document;
                self.open_document(path.clone(), window, cx);
            }
        }
        cx.notify();
    }

    fn open_canvas(&mut self, path: app::WorkspacePath, cx: &mut Context<Self>) {
        if let Some(canvas) = &self.canvas {
            let id = canvas.read(cx).canvas_id();
            if let Ok(view) = self.app_state.read(cx).handle().canvas_view(&id)
                && view.path() == &path
            {
                return;
            }
        }
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        cx.spawn(async move |this, cx| {
            let Ok(view) = handle.open_canvas(&path).await else {
                return;
            };
            let id = *view.id();
            let counters = crate::perf::counters();
            if let Some(this) = this.upgrade() {
                this.update(cx, |workspace, cx| {
                    workspace.canvas =
                        Some(cx.new(|cx| CanvasPanel::new(id, app_state, prefs, counters, cx)));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_document(
        &mut self,
        path: app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .document
            .as_ref()
            .is_some_and(|document| document.read(cx).path() == &path)
        {
            return;
        }
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        self.document = Some(cx.new(|cx| DocumentPanel::open(path, app_state, prefs, window, cx)));
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: CenterMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    fn close_tab(&mut self, target: WorkspaceTabTarget, cx: &mut Context<Self>) {
        self.tabs.close(&target);
        if self.tabs.is_empty() {
            self.mode = CenterMode::Canvas;
        }
        cx.notify();
    }

    fn run_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(canvas) = self
            .canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).canvas_id())
        else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.run_canvas(&canvas, app::RunScope::All) {
            self.error = Some(error);
            cx.notify();
        }
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let name = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.name().to_owned())
            .unwrap_or_else(|| "Openflow".to_owned());
        cx.spawn(async move |this, cx| {
            let target = match handle
                .select_save_file(app::project_export_file_name(&name))
                .await
            {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            if let Ok(task) = handle.export_project(target)
                && let Err(error) = task.result().await
            {
                logging::warn!(reason = ?error, "project export failed");
            }
        })
        .detach();
    }
}

impl gpui_kit::EventEmitter<Navigate> for WorkspaceShell {}

impl Render for WorkspaceShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project_name = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.name().to_owned())
            .unwrap_or_else(|| t!("workspace.tab.root_dir").into_owned());
        let save_badge = self
            .canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).canvas_id())
            .and_then(|canvas| self.app_state.read(cx).canvas_save_state(&canvas))
            .map(canvas_save_badge);
        let badge = match save_badge {
            Some(CanvasSaveBadgeState::Saved) => t!("workspace.status.saved").into_owned(),
            Some(CanvasSaveBadgeState::Unsaved) => t!("workspace.status.unsaved").into_owned(),
            Some(CanvasSaveBadgeState::Saving) => t!("workspace.status.saving").into_owned(),
            Some(CanvasSaveBadgeState::Conflict) => t!("workspace.status.conflict").into_owned(),
            Some(CanvasSaveBadgeState::Failed) => t!("workspace.status.failed").into_owned(),
            None => String::new(),
        };
        let mode = self.mode;
        let mut tab_bar = h_flex().items_center().gap_1().p_2();
        tab_bar = tab_bar.child(
            Button::new("workspace-projects")
                .ghost()
                .label(t!("workspace.tab.projects"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Projects)))),
        );
        for tab in self.tabs.tabs().to_vec() {
            let target = tab.target.clone();
            let label = target
                .path()
                .as_str()
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(t!("workspace.tab.root_dir").as_ref())
                .to_owned();
            let close_target = target.clone();
            let open_target = target.clone();
            let active = self
                .tabs
                .active_target()
                .is_some_and(|active| active == &target);
            tab_bar = tab_bar.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .when(active, |row| row.bg(cx.theme().secondary))
                    .rounded(cx.theme().radius)
                    .px_2()
                    .py_1()
                    .child(
                        Button::new(format!("workspace-tab-{}", target.path().as_str()))
                            .ghost()
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_target(open_target.clone(), true, window, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("workspace-tab-close-{}", target.path().as_str()))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_tab(close_target.clone(), cx);
                            })),
                    ),
            );
        }
        let center = if self.show_search {
            self.search.clone().cached(full_size()).into_any_element()
        } else {
            match mode {
                CenterMode::Canvas => self
                    .canvas
                    .as_ref()
                    .map(|canvas| canvas.clone().cached(full_size()).into_any_element())
                    .unwrap_or_else(|| {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .child(Label::new(t!("canvas.empty.no_canvas")))
                            .into_any_element()
                    }),
                CenterMode::Document => self
                    .document
                    .as_ref()
                    .map(|document| document.clone().cached(full_size()).into_any_element())
                    .unwrap_or_else(|| {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .child(Label::new(t!("doc.empty.no_document")))
                            .into_any_element()
                    }),
                CenterMode::Split => h_flex()
                    .size_full()
                    .items_stretch()
                    .child(
                        v_flex().flex_1().min_w_0().min_h_0().child(
                            self.document
                                .as_ref()
                                .map(|document| {
                                    document.clone().cached(full_size()).into_any_element()
                                })
                                .unwrap_or_else(|| div().into_any_element()),
                        ),
                    )
                    .child(
                        v_flex().flex_1().min_w_0().min_h_0().child(
                            self.canvas
                                .as_ref()
                                .map(|canvas| canvas.clone().cached(full_size()).into_any_element())
                                .unwrap_or_else(|| div().into_any_element()),
                        ),
                    )
                    .into_any_element(),
            }
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Label::new(project_name).text_sm())
                            .child(
                                Label::new(badge.clone())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("workspace-run")
                                    .ghost()
                                    .label(t!("workspace.titlebar.run"))
                                    .disabled(mode != CenterMode::Canvas)
                                    .on_click(cx.listener(|this, _, _, cx| this.run_canvas(cx))),
                            )
                            .child(
                                Button::new("workspace-share")
                                    .ghost()
                                    .label(t!("workspace.titlebar.share"))
                                    .on_click(cx.listener(|this, _, _, cx| this.share(cx))),
                            )
                            .child(
                                Button::new("workspace-search")
                                    .ghost()
                                    .label(t!("doc.search.title"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_search = !this.show_search;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("workspace-mode-canvas")
                                    .ghost()
                                    .label(t!("workspace.mode.canvas"))
                                    .when(mode == CenterMode::Canvas, |button| {
                                        button.selected(true)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_mode(CenterMode::Canvas, cx);
                                    })),
                            )
                            .child(
                                Button::new("workspace-mode-document")
                                    .ghost()
                                    .label(t!("workspace.mode.document"))
                                    .when(mode == CenterMode::Document, |button| {
                                        button.selected(true)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_mode(CenterMode::Document, cx);
                                    })),
                            )
                            .child(
                                Button::new("workspace-mode-split")
                                    .ghost()
                                    .label(t!("workspace.mode.split"))
                                    .when(mode == CenterMode::Split, |button| button.selected(true))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_mode(CenterMode::Split, cx);
                                    })),
                            ),
                    ),
            )
            .child(tab_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        self.left
                            .clone()
                            .cached(StyleRefinement::default().w(px(240.0)).h_full()),
                    )
                    .child(v_flex().flex_1().min_w_0().min_h_0().child(center))
                    .child(
                        v_flex()
                            .w(px(380.0))
                            .min_w(px(320.0))
                            .h_full()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.agent.clone().cached(full_size())),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(Label::new(badge.clone()).text_xs())
                    .child(
                        Label::new(
                            self.canvas
                                .as_ref()
                                .map(|canvas| {
                                    let canvas = canvas.read(cx);
                                    format!("{} · {}", canvas.node_count(), canvas.edge_count())
                                })
                                .unwrap_or_default(),
                        )
                        .text_xs(),
                    ),
            )
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}

fn full_size() -> StyleRefinement {
    StyleRefinement::default().size_full()
}
