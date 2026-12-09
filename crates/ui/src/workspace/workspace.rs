use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::{Tag, TagVariant};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::agent::panel::AgentPanel;
use crate::canvas::panel::CanvasPanel;
use crate::canvas::save_status::{
    CanvasSaveBadgeState, canvas_save_badge as canvas_save_badge_state, open_canvas_conflict_dialog,
};
use crate::document::panel::{DocumentDirtyChanged, DocumentPanel};
use crate::shell::root::{Navigate, Route, control_size};
use crate::snapshot::SnapshotOverlay;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences, WorkspaceLayoutState};
use crate::workspace::file_tree::{FileTreeEvent, LeftSidebarPanel};
use crate::workspace::search::{OpenSearchDocument, ProjectSearchPanel};
use crate::workspace::tabs::{
    CenterMode, TabStripModel, WorkspaceTabTarget, tab_file_name, tab_labels,
};

actions!(openflow_workspace, [ToggleLeftPanel, ToggleRightPanel]);

pub fn workspace_key_bindings() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("secondary-b", Box::new(ToggleLeftPanel)),
        ("secondary-j", Box::new(ToggleRightPanel)),
    ]
}

const LEFT_WIDTH_DEFAULT: f32 = 240.0;
const LEFT_WIDTH_MIN: f32 = 180.0;
const LEFT_WIDTH_MAX: f32 = 420.0;
const RIGHT_WIDTH_DEFAULT: f32 = 380.0;
const RIGHT_WIDTH_MIN: f32 = 320.0;
const RIGHT_WIDTH_MAX: f32 = 640.0;

struct SaveBadge {
    state: CanvasSaveBadgeState,
    label: SharedString,
    tooltip: SharedString,
}

pub struct WorkspaceShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    tabs: TabStripModel,
    mode: CenterMode,
    layout: WorkspaceLayoutState,
    canvas: Option<Entity<CanvasPanel>>,
    canvas_path: Option<app::WorkspacePath>,
    document: Option<Entity<DocumentPanel>>,
    agent: Entity<AgentPanel>,
    left: Entity<LeftSidebarPanel>,
    search: Entity<ProjectSearchPanel>,
    show_search: bool,
    run_task: Option<app::TaskHandle<app::CanvasRunOutput>>,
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
        let left = cx.new(|cx| LeftSidebarPanel::new(app_state.clone(), window, cx));
        let search = cx.new(|cx| ProjectSearchPanel::new(app_state.clone(), window, cx));
        let search_for_subscription = search.clone();
        let mut shell = Self {
            app_state: app_state.clone(),
            prefs,
            tabs: TabStripModel::new(),
            mode: CenterMode::Canvas,
            layout: WorkspaceLayoutState::default(),
            canvas: None,
            canvas_path: None,
            document: None,
            agent,
            left,
            search,
            show_search: false,
            run_task: None,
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
                FileTreeEvent::InsertSkill(skill) => this.agent.update(cx, |agent, cx| {
                    agent.insert_skill_command(skill, window, cx);
                }),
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
        self.load_layout(cx);
        if self.app_state.read(cx).project().is_none() {
            self.canvas = None;
            self.canvas_path = None;
            self.document = None;
            self.tabs = TabStripModel::new();
            return;
        }
        if let Some(path) = self.canvas_path.clone() {
            let current = self
                .canvas
                .as_ref()
                .map(|canvas| canvas.read(cx).canvas_id());
            if let Some(canvas_id) = self.canvas_for_path(&path, cx)
                && Some(canvas_id) != current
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
                self.canvas_path = Some(path.clone());
                self.tabs.open_pinned(WorkspaceTabTarget::Canvas(path));
            }
        }
        cx.notify();
    }

    fn load_layout(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.app_state.read(cx).project() else {
            self.layout = WorkspaceLayoutState::default();
            return;
        };
        let key = project.directory().to_string_lossy().into_owned();
        self.layout = self
            .prefs
            .read(cx)
            .layout_for(&key)
            .cloned()
            .unwrap_or_default();
    }

    fn project_key(&self, cx: &App) -> Option<String> {
        self.app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_string_lossy().into_owned())
    }

    fn canvas_for_path(&self, path: &app::WorkspacePath, cx: &App) -> Option<app::CanvasId> {
        let state = self.app_state.read(cx);
        let handle = state.handle();
        state
            .snapshot()
            .canvases()
            .iter()
            .map(|save| *save.canvas())
            .find(|canvas| {
                handle
                    .canvas_view(canvas)
                    .is_ok_and(|view| view.path() == path)
            })
    }

    fn persist_layout(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.project_key(cx) else {
            return;
        };
        let layout = self.layout.clone();
        self.prefs.update(cx, |prefs, cx| {
            prefs.store_layout(key, layout, cx);
        });
    }

    fn left_width(&self) -> f32 {
        if self.layout.left_width > 0.0 {
            self.layout.left_width.clamp(LEFT_WIDTH_MIN, LEFT_WIDTH_MAX)
        } else {
            LEFT_WIDTH_DEFAULT
        }
    }

    fn right_width(&self) -> f32 {
        if self.layout.right_width > 0.0 {
            self.layout
                .right_width
                .clamp(RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX)
        } else {
            RIGHT_WIDTH_DEFAULT
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.refresh_project(cx);
    }

    pub fn tabs(&self) -> &TabStripModel {
        &self.tabs
    }

    pub fn toggle_left_panel(&mut self, cx: &mut Context<Self>) {
        self.layout.left_collapsed = !self.layout.left_collapsed;
        self.persist_layout(cx);
        cx.notify();
    }

    pub fn toggle_right_panel(&mut self, cx: &mut Context<Self>) {
        self.layout.right_collapsed = !self.layout.right_collapsed;
        self.persist_layout(cx);
        cx.notify();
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

    pub(crate) fn snapshot_open_file_dialog(
        &mut self,
        overlay: SnapshotOverlay,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match overlay {
            SnapshotOverlay::WorkspaceFileRename => {
                self.left
                    .update(cx, |left, cx| left.start_rename(path, window, cx));
                Ok(())
            }
            SnapshotOverlay::WorkspaceFileDeleteConfirm => {
                self.left
                    .update(cx, |left, cx| left.confirm_delete(path, false, window, cx));
                Ok(())
            }
            SnapshotOverlay::NewProject
            | SnapshotOverlay::CommandPalette
            | SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::SettingsAddConnector
            | SnapshotOverlay::SettingsTextProviderEditor
            | SnapshotOverlay::SettingsTextModelEditor
            | SnapshotOverlay::SettingsMediaConfigure
            | SnapshotOverlay::SettingsMediaCostReminder
            | SnapshotOverlay::SettingsLogsExport
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu
            | SnapshotOverlay::ProjectsRename => Err(format!(
                "{} is not a workspace file overlay",
                overlay.slug()
            )),
        }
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
                    workspace.canvas_path = Some(path.clone());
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
        let document = cx.new(|cx| DocumentPanel::open(path, app_state, prefs, window, cx));
        let subscription = cx.subscribe(&document, |_, _, _: &DocumentDirtyChanged, cx| {
            cx.notify();
        });
        self._subscriptions.push(subscription);
        self.document = Some(document);
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: CenterMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    fn show_active_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.tabs.active_target().cloned() else {
            self.mode = CenterMode::Canvas;
            cx.notify();
            return;
        };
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

    fn close_tab(
        &mut self,
        target: WorkspaceTabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.close(&target);
        self.show_active_target(window, cx);
    }

    fn close_others(
        &mut self,
        keep: WorkspaceTabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.close_others(&keep);
        self.show_active_target(window, cx);
    }

    fn close_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.close_all();
        self.show_active_target(window, cx);
    }

    fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.reopen_closed().is_some() {
            self.show_active_target(window, cx);
        }
        cx.notify();
    }

    fn toggle_search(&mut self, cx: &mut Context<Self>) {
        self.show_search = !self.show_search;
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
        match handle.run_canvas(&canvas, app::RunScope::All) {
            Ok(task) => self.run_task = Some(task),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn stop_run(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.run_task.take() {
            task.cancel();
        }
        cx.notify();
    }

    fn run_active(&self, cx: &App) -> bool {
        self.run_task.as_ref().is_some_and(|run| {
            self.app_state
                .read(cx)
                .snapshot()
                .tasks()
                .iter()
                .any(|task| {
                    task.id() == run.id()
                        && matches!(
                            task.state(),
                            app::TaskState::Queued | app::TaskState::Running
                        )
                })
        })
    }

    fn target_modified(&self, target: &WorkspaceTabTarget, cx: &App) -> bool {
        match target {
            WorkspaceTabTarget::Canvas(path) => {
                if self.canvas_path.as_ref() != Some(path) {
                    return false;
                }
                self.canvas
                    .as_ref()
                    .map(|canvas| canvas.read(cx).canvas_id())
                    .and_then(|canvas| self.app_state.read(cx).canvas_save_state(&canvas))
                    .is_some_and(|state| state.is_modified())
            }
            WorkspaceTabTarget::Document(path) => self.document.as_ref().is_some_and(|document| {
                let document = document.read(cx);
                document.path() == path && document.is_dirty()
            }),
        }
    }

    fn save_badge(&self, cx: &App) -> Option<SaveBadge> {
        let canvas = self.canvas.as_ref()?.read(cx).canvas_id();
        let state = self.app_state.read(cx).canvas_save_state(&canvas)?;
        let badge = canvas_save_badge_state(state);
        let label = match badge {
            CanvasSaveBadgeState::Saved => t!("workspace.status.saved"),
            CanvasSaveBadgeState::Unsaved => t!("workspace.status.unsaved"),
            CanvasSaveBadgeState::Saving => t!("workspace.status.saving"),
            CanvasSaveBadgeState::Conflict => t!("workspace.status.conflict"),
            CanvasSaveBadgeState::Failed => t!("workspace.status.failed"),
        }
        .into_owned();
        let tooltip = match badge {
            CanvasSaveBadgeState::Failed => state
                .save_error()
                .map(|error| crate::i18n::localize_error(error).message)
                .unwrap_or_else(|| t!("workspace.status.retry_save").into_owned()),
            CanvasSaveBadgeState::Saved
            | CanvasSaveBadgeState::Unsaved
            | CanvasSaveBadgeState::Saving
            | CanvasSaveBadgeState::Conflict => label.clone(),
        };
        Some(SaveBadge {
            state: badge,
            label: SharedString::from(label),
            tooltip: SharedString::from(tooltip),
        })
    }

    fn render_save_badge(&self, badge: &SaveBadge, cx: &mut Context<Self>) -> AnyElement {
        let dot_color = match badge.state {
            CanvasSaveBadgeState::Saved => cx.theme().success,
            CanvasSaveBadgeState::Unsaved | CanvasSaveBadgeState::Conflict => cx.theme().warning,
            CanvasSaveBadgeState::Saving => cx.theme().info,
            CanvasSaveBadgeState::Failed => cx.theme().danger,
        };
        let (interactive_variant, text_color) = match badge.state {
            CanvasSaveBadgeState::Saved
            | CanvasSaveBadgeState::Unsaved
            | CanvasSaveBadgeState::Saving => (None, cx.theme().muted_foreground),
            CanvasSaveBadgeState::Conflict => (Some(ButtonVariant::Warning), cx.theme().warning),
            CanvasSaveBadgeState::Failed => (Some(ButtonVariant::Danger), cx.theme().danger),
        };
        let dot = div()
            .size_1p5()
            .flex_shrink_0()
            .rounded_full()
            .bg(dot_color);
        let label = Label::new(badge.label.clone())
            .text_xs()
            .text_color(text_color);
        match interactive_variant {
            Some(variant) => Button::new("workspace-save-badge")
                .with_variant(variant)
                .outline()
                .xsmall()
                .px_2()
                .rounded(cx.theme().radius_full())
                .tooltip(badge.tooltip.clone())
                .accessibility_label(badge.tooltip.clone())
                .child(h_flex().items_center().gap_1p5().child(dot).child(label))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_save_badge_dialog(window, cx);
                }))
                .into_any_element(),
            None => Tag::new()
                .with_variant(TagVariant::Secondary)
                .outline()
                .small()
                .rounded_full()
                .gap_1p5()
                .px_2()
                .py_0p5()
                .child(dot)
                .child(label)
                .into_any_element(),
        }
    }

    fn open_save_badge_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(canvas) = self
            .canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).canvas_id())
        else {
            return;
        };
        let Some(state) = self.app_state.read(cx).canvas_save_state(&canvas).cloned() else {
            return;
        };
        let file_name = self
            .canvas_path
            .as_ref()
            .and_then(|path| path.as_str().rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or_default()
            .to_owned();
        match canvas_save_badge_state(&state) {
            CanvasSaveBadgeState::Conflict => {
                let external_removed = match state.external_change() {
                    Some(app::ExternalFileChange::Removed) => true,
                    Some(app::ExternalFileChange::Modified { .. }) | None => false,
                    _ => false,
                };
                open_canvas_conflict_dialog(
                    canvas,
                    file_name,
                    external_removed,
                    self.app_state.clone(),
                    window,
                    cx,
                );
            }
            CanvasSaveBadgeState::Failed => {
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn(async move |_this, cx| {
                    if let Err(error) = handle.save_canvas(&canvas, None).await {
                        cx.update(|cx| ErrorCenter::report("canvas.save", error, cx));
                    }
                })
                .detach();
            }
            CanvasSaveBadgeState::Saved
            | CanvasSaveBadgeState::Unsaved
            | CanvasSaveBadgeState::Saving => {}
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

    fn history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent
            .update(cx, |agent, cx| agent.open_history_sheet(window, cx));
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let targets = self
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.target.clone())
            .collect::<Vec<_>>();
        let root_label = t!("workspace.tab.root_dir").into_owned();
        let labels = tab_labels(&targets, &root_label);
        let workspace = cx.entity().downgrade();
        let closed_count = self.tabs.closed_count();
        let size = control_size(cx);

        let tabs = targets
            .iter()
            .zip(labels)
            .map(|(target, label)| {
                let active = self
                    .tabs
                    .active_target()
                    .is_some_and(|active| active == target);
                let icon = match target {
                    WorkspaceTabTarget::Canvas(_) => IconName::Workflow,
                    WorkspaceTabTarget::Document(_) => IconName::FileText,
                };
                let modified = self.target_modified(target, cx);
                let close_target = target.clone();
                let middle_target = target.clone();
                let open_target = target.clone();
                let target_kind = match target {
                    WorkspaceTabTarget::Canvas(_) => "canvas",
                    WorkspaceTabTarget::Document(_) => "document",
                };
                let tab_group = SharedString::from(format!(
                    "workspace-tab-{target_kind}-{}",
                    target.path().as_str()
                ));
                let close = Button::new(format!(
                    "workspace-tab-close-{target_kind}-{}",
                    target.path().as_str()
                ))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::X))
                .tooltip(t!("workspace.tab.close"))
                .accessibility_label(t!("workspace.tab.close"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_tab(close_target.clone(), window, cx);
                }));
                Tab::new()
                    .group(tab_group.clone())
                    .prefix(
                        h_flex()
                            .items_center()
                            .child(Icon::new(icon).with_size(size)),
                    )
                    .label(label)
                    .selected(active)
                    .suffix(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .when(modified, |row| {
                                row.child(div().size_1p5().rounded_full().bg(cx.theme().warning))
                            })
                            .child(
                                div()
                                    .when(!active, |slot| {
                                        slot.opacity(0.0)
                                            .group_hover(tab_group, |style| style.opacity(1.0))
                                    })
                                    .child(close),
                            ),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.is_middle_click() {
                            cx.stop_propagation();
                            this.close_tab(middle_target.clone(), window, cx);
                        } else {
                            this.open_target(open_target.clone(), true, window, cx);
                        }
                    }))
            })
            .collect::<Vec<_>>();

        let context_targets = targets.clone();
        let context_workspace = workspace;
        TabBar::new("workspace-tabs")
            .underline()
            .with_size(size)
            .prefix(
                h_flex()
                    .items_center()
                    .gap_2()
                    .pl_2()
                    .pr_3()
                    .child(
                        Button::new("workspace-projects")
                            .ghost()
                            .with_size(size)
                            .text_color(cx.theme().muted_foreground)
                            .icon(Icon::new(IconName::ChevronLeft))
                            .label(t!("workspace.tab.projects"))
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Projects))),
                            ),
                    )
                    .child(div().w(px(1.0)).h_4().bg(cx.theme().border)),
            )
            .suffix(
                h_flex()
                    .items_center()
                    .px_2()
                    .child(self.mode_control(size, cx)),
            )
            .when_some(self.tabs.active_index(), |bar, active| {
                bar.selected_index(active)
            })
            .children(tabs)
            .context_menu(move |index, menu, _window, _cx| {
                let Some(target) = context_targets.get(index).cloned() else {
                    return menu;
                };
                let close = context_workspace.clone();
                let close_target = target.clone();
                let close_others = context_workspace.clone();
                let close_others_target = target.clone();
                let close_all = context_workspace.clone();
                let reopen = context_workspace.clone();
                menu.item(
                    PopupMenuItem::new(t!("workspace.tab.close").into_owned())
                        .icon(Icon::new(IconName::X))
                        .on_click(move |_, _, cx| {
                            run_workspace_action(&close, cx, |this, window, cx| {
                                this.close_tab(close_target.clone(), window, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(t!("workspace.tab.close_others").into_owned()).on_click(
                        move |_, _, cx| {
                            run_workspace_action(&close_others, cx, |this, window, cx| {
                                this.close_others(close_others_target.clone(), window, cx)
                            });
                        },
                    ),
                )
                .item(
                    PopupMenuItem::new(t!("workspace.tab.close_all").into_owned()).on_click(
                        move |_, _, cx| {
                            run_workspace_action(&close_all, cx, |this, window, cx| {
                                this.close_all(window, cx)
                            });
                        },
                    ),
                )
                .separator()
                .item(
                    PopupMenuItem::new(t!("workspace.tab.reopen").into_owned())
                        .disabled(closed_count == 0)
                        .on_click(move |_, _, cx| {
                            run_workspace_action(&reopen, cx, |this, window, cx| {
                                this.reopen_closed(window, cx)
                            });
                        }),
                )
            })
            .into_any_element()
    }

    fn mode_control(&self, size: Size, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = match self.mode {
            CenterMode::Canvas => 0,
            CenterMode::Document => 1,
            CenterMode::Split => 2,
        };
        TabBar::new("workspace-mode")
            .segmented()
            .with_size(size)
            .selected_index(selected)
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                let mode = match index {
                    0 => CenterMode::Canvas,
                    1 => CenterMode::Document,
                    _ => CenterMode::Split,
                };
                this.set_mode(mode, cx);
            }))
            .child(Tab::new().label(t!("workspace.mode.canvas")))
            .child(Tab::new().label(t!("workspace.mode.document")))
            .child(Tab::new().label(t!("workspace.mode.split")))
    }

    fn center(&self) -> AnyElement {
        if self.show_search {
            return self.search.clone().cached(full_size()).into_any_element();
        }
        match self.mode {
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
                            .map(|document| document.clone().cached(full_size()).into_any_element())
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
    }

    fn columns(&self, cx: &mut Context<Self>) -> AnyElement {
        let group_id = self
            .project_key(cx)
            .map(|key| format!("workspace-columns-{key}"))
            .unwrap_or_else(|| "workspace-columns".to_owned());
        let workspace = cx.entity().downgrade();
        h_resizable(group_id)
            .child(
                resizable_panel()
                    .size(px(self.left_width()))
                    .size_range(px(LEFT_WIDTH_MIN)..px(LEFT_WIDTH_MAX))
                    .visible(!self.layout.left_collapsed)
                    .child(self.left.clone().cached(full_size())),
            )
            .child(
                resizable_panel().child(
                    v_flex()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .child(self.center()),
                ),
            )
            .child(
                resizable_panel()
                    .size(px(self.right_width()))
                    .size_range(px(RIGHT_WIDTH_MIN)..px(RIGHT_WIDTH_MAX))
                    .visible(!self.layout.right_collapsed)
                    .child(self.agent.clone().cached(full_size())),
            )
            .on_resize(move |state, _window, cx| {
                let sizes = state.read(cx).sizes().clone();
                let left = sizes.first().map(|size| size.as_f32());
                let right = sizes.get(2).map(|size| size.as_f32());
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |workspace, cx| {
                        if let Some(width) = left.filter(|width| *width > 0.0) {
                            workspace.layout.left_width = width;
                        }
                        if let Some(width) = right.filter(|width| *width > 0.0) {
                            workspace.layout.right_width = width;
                        }
                        workspace.persist_layout(cx);
                    });
                }
            })
            .into_any_element()
    }
}

fn run_workspace_action(
    workspace: &WeakEntity<WorkspaceShell>,
    cx: &mut App,
    action: impl FnOnce(&mut WorkspaceShell, &mut Window, &mut Context<WorkspaceShell>),
) {
    if let Err(error) =
        workspace.update_in(cx, |workspace, window, cx| action(workspace, window, cx))
    {
        logging::warn!(reason = ?error, "workspace action failed");
    }
}

fn document_type_key(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("md") | Some("markdown") => "workspace.status.type_markdown",
        _ => "workspace.status.type_text",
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
        let file_label = self
            .tabs
            .active_target()
            .map(|target| tab_file_name(target).to_owned())
            .unwrap_or_default();
        let save_badge = self.save_badge(cx);
        let size = control_size(cx);
        let running = self
            .app_state
            .read(cx)
            .snapshot()
            .tasks()
            .iter()
            .filter(|task| {
                matches!(
                    task.state(),
                    app::TaskState::Queued | app::TaskState::Running
                )
            })
            .count();
        let awaiting_review = self
            .app_state
            .read(cx)
            .snapshot()
            .tasks()
            .iter()
            .filter(|task| matches!(task.state(), app::TaskState::ResultUnknown(_)))
            .count();
        let degraded_count = self
            .app_state
            .read(cx)
            .snapshot()
            .unavailable_capabilities()
            .len();
        let degraded_tooltip = self
            .app_state
            .read(cx)
            .snapshot()
            .unavailable_capabilities()
            .first()
            .map(|error| crate::i18n::localize_error(error).message)
            .unwrap_or_else(|| {
                t!(
                    "workspace.status.capabilities_degraded",
                    count = degraded_count
                )
                .into_owned()
            });
        let degraded_label = t!(
            "workspace.status.capabilities_degraded",
            count = degraded_count
        )
        .into_owned();
        let nodes_edges = self
            .canvas
            .as_ref()
            .map(|canvas| {
                let canvas = canvas.read(cx);
                t!(
                    "workspace.status.nodes_edges",
                    nodes = canvas.node_count(),
                    edges = canvas.edge_count()
                )
                .into_owned()
            })
            .unwrap_or_default();
        let zoom = self
            .canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).zoom_entity());
        let show_canvas = self.canvas.is_some() && self.mode != CenterMode::Document;
        let show_document = self.document.is_some() && self.mode != CenterMode::Canvas;
        let document_type = if show_document {
            self.document.as_ref().and_then(|document| {
                let path = document.read(cx).path().as_str();
                if path.is_empty() {
                    None
                } else {
                    Some(t!(document_type_key(path)).into_owned())
                }
            })
        } else {
            None
        };
        let run_active = self.run_active(cx);
        let run_button = if run_active {
            Button::new("workspace-run")
                .danger()
                .outline()
                .with_size(size)
                .icon(Icon::new(IconName::Square))
                .label(t!("workspace.titlebar.stop"))
                .on_click(cx.listener(|this, _, _, cx| this.stop_run(cx)))
        } else {
            Button::new("workspace-run")
                .primary()
                .with_size(size)
                .icon(Icon::new(IconName::Play))
                .label(t!("workspace.titlebar.run"))
                .disabled(self.mode != CenterMode::Canvas || self.canvas.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.run_canvas(cx)))
        };
        let title_bar = h_flex()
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
                    .when(!file_label.is_empty(), |row| {
                        row.child(
                            Label::new("/")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(Label::new(file_label).text_sm())
                    })
                    .when_some(save_badge.as_ref(), |row, badge| {
                        row.child(self.render_save_badge(badge, cx))
                    }),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("workspace-search")
                            .ghost()
                            .with_size(size)
                            .icon(Icon::new(IconName::Search))
                            .tooltip(t!("doc.search.title"))
                            .accessibility_label(t!("doc.search.title"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_search(cx))),
                    )
                    .child(
                        Button::new("workspace-history")
                            .ghost()
                            .with_size(size)
                            .icon(Icon::new(IconName::RotateCcw))
                            .label(t!("workspace.titlebar.history"))
                            .on_click(cx.listener(|this, _, window, cx| this.history(window, cx))),
                    )
                    .child(
                        Button::new("workspace-share")
                            .ghost()
                            .with_size(size)
                            .icon(Icon::new(IconName::Share2))
                            .label(t!("workspace.titlebar.share"))
                            .on_click(cx.listener(|this, _, _, cx| this.share(cx))),
                    )
                    .child(run_button),
            );
        let tab_bar = self.tab_bar(cx);
        let columns = self.columns(cx);
        let muted = cx.theme().muted_foreground;
        let status_bar = h_flex()
            .min_h_6()
            .items_center()
            .justify_between()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_color(muted)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(running > 0, |row| {
                        row.child(
                            Label::new(
                                t!("workspace.status.tasks_running", count = running).into_owned(),
                            )
                            .text_xs()
                            .text_color(muted),
                        )
                    })
                    .when(awaiting_review > 0, |row| {
                        row.child(
                            Label::new(
                                t!(
                                    "workspace.status.tasks_awaiting_review",
                                    count = awaiting_review
                                )
                                .into_owned(),
                            )
                            .text_xs()
                            .text_color(muted),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(show_canvas && !nodes_edges.is_empty(), |row| {
                        row.child(Label::new(nodes_edges).text_xs().text_color(muted))
                            .when_some(zoom, |row, zoom| row.child(zoom))
                    })
                    .when_some(document_type, |row, kind| {
                        row.child(Label::new(kind).text_xs().text_color(muted))
                    })
                    .when(degraded_count > 0, |row| {
                        row.child(
                            Button::new("workspace-capabilities")
                                .ghost()
                                .xsmall()
                                .icon(
                                    Icon::new(IconName::TriangleAlert)
                                        .text_color(cx.theme().warning),
                                )
                                .tooltip(degraded_tooltip.clone())
                                .accessibility_label(degraded_label.clone())
                                .disabled(true),
                        )
                    }),
            );
        v_flex()
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, _, cx| {
                this.toggle_left_panel(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| {
                this.toggle_right_panel(cx);
            }))
            .child(title_bar)
            .child(tab_bar)
            .child(v_flex().flex_1().min_h_0().child(columns))
            .child(status_bar)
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
