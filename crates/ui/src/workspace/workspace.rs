use gpui_kit::base::Selectable;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::agent::panel::AgentPanel;
use crate::canvas::panel::CanvasPanel;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, UiPreferences};
use crate::workspace::file_tree::LeftSidebarPanel;
use crate::workspace::tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};

pub struct WorkspaceShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    tabs: TabStripModel,
    mode: CenterMode,
    canvas: Option<Entity<CanvasPanel>>,
    agent: Entity<AgentPanel>,
    left: Entity<LeftSidebarPanel>,
}

impl WorkspaceShell {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let counters = crate::perf::counters();
        let canvas_id = app_state
            .read(cx)
            .snapshot()
            .canvases()
            .first()
            .map(|state| *state.canvas());
        let canvas = canvas_id.map(|canvas_id| {
            cx.new(|cx| {
                CanvasPanel::new(
                    canvas_id,
                    app_state.clone(),
                    prefs.clone(),
                    counters.clone(),
                    cx,
                )
            })
        });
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
        let shell = Self {
            app_state: app_state.clone(),
            prefs,
            tabs: TabStripModel::new(),
            mode: CenterMode::Canvas,
            canvas,
            agent,
            left,
        };
        cx.subscribe(
            &app_state,
            |this, _, event: &crate::state::AppStateEvent, cx| {
                if matches!(
                    event,
                    crate::state::AppStateEvent::ProjectChanged
                        | crate::state::AppStateEvent::SnapshotReplaced
                        | crate::state::AppStateEvent::CanvasChanged { .. }
                ) {
                    this.refresh_canvas(cx);
                }
            },
        )
        .detach();
        shell
    }

    fn refresh_canvas(&mut self, cx: &mut Context<Self>) {
        let canvas_id = self
            .app_state
            .read(cx)
            .snapshot()
            .canvases()
            .first()
            .map(|state| *state.canvas());
        if self.canvas.is_none()
            && let Some(canvas_id) = canvas_id
        {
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
            cx.notify();
        }
    }

    pub fn activate(&mut self, _cx: &mut Context<Self>) {}

    pub fn tabs(&self) -> &TabStripModel {
        &self.tabs
    }

    pub fn open_target(
        &mut self,
        target: WorkspaceTabTarget,
        pinned: bool,
        cx: &mut Context<Self>,
    ) {
        if pinned {
            self.tabs.open_pinned(target);
        } else {
            self.tabs.open_preview(target);
        }
        self.mode = if self
            .tabs
            .active_target()
            .is_some_and(WorkspaceTabTarget::is_canvas)
        {
            CenterMode::Canvas
        } else {
            CenterMode::Document
        };
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: CenterMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }
}

impl gpui_kit::EventEmitter<Navigate> for WorkspaceShell {}

impl Render for WorkspaceShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.prefs;
        let project = self.app_state.read(cx).project().cloned();
        let project_name = project
            .as_ref()
            .map(|project| project.name().to_owned())
            .unwrap_or_else(|| t!("workspace.tab.root_dir").into_owned());
        let mode = self.mode;
        let mut tab_bar = h_flex().items_center().gap_1().p_2();
        tab_bar = tab_bar.child(
            Button::new("workspace-projects")
                .ghost()
                .label(t!("workspace.tab.projects"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Projects)))),
        );
        for (index, tab) in self.tabs.tabs().iter().enumerate() {
            let target = tab.target.clone();
            let label = target
                .path()
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or(target.path().as_str())
                .to_owned();
            tab_bar = tab_bar.child(
                Button::new(format!("workspace-tab-{index}"))
                    .ghost()
                    .label(label)
                    .when(self.tabs.active_index() == Some(index), |button| {
                        button.selected(true)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_target(target.clone(), true, cx);
                    })),
            );
        }
        let center = match mode {
            CenterMode::Canvas => t!("workspace.mode.canvas").into_owned(),
            CenterMode::Document => t!("workspace.mode.document").into_owned(),
            CenterMode::Split => t!("workspace.mode.split").into_owned(),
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
                    .child(Label::new(project_name).text_sm())
                    .child(
                        h_flex()
                            .gap_1()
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
                    .child(self.left.clone())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when(mode == CenterMode::Canvas, |view| {
                                if let Some(canvas) = &self.canvas {
                                    view.child(canvas.clone())
                                } else {
                                    view.child(
                                        v_flex()
                                            .size_full()
                                            .items_center()
                                            .justify_center()
                                            .child(Label::new(t!("canvas.empty.no_canvas"))),
                                    )
                                }
                            })
                            .when(mode != CenterMode::Canvas, |view| {
                                view.child(
                                    v_flex()
                                        .size_full()
                                        .items_center()
                                        .justify_center()
                                        .child(Label::new(center.clone()).text_2xl()),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .w(px(360.0))
                            .min_w(px(280.0))
                            .h_full()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.agent.clone()),
                    ),
            )
    }
}
