use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use app::{
    TaskId, TaskProgress, TaskResult, TaskResultPath, TaskSnapshot, TaskSource, TaskState, TaskType,
};
use gpui_kit::assets::IconName as ConceptIcon;
use gpui_kit::base::{Scrollbar, ScrollbarMode, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Task, WeakEntity, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, Interaction, TypographyRole};

use crate::design::media::frame::{MediaItem, MediaSource};
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult};
use crate::format;
use crate::i18n::{localize_error, localize_stage};
use crate::state::runtime::{run_task, runtime_unavailable};
use crate::state::{AppState, AppStateEvent, ErrorCenter};

use super::count_badge::CountBadge;
use super::icons::{Concept, concept};
use super::rolling_number::RollingNumber;
use super::scroll_region::{contain_vertical_scroll, persistent_scroll_handle};
use super::second_ticker::SecondTicker;
use super::toast::Toast;
use super::{
    IconButton, StatusDot, StatusTone, action_button, action_button_sized, scaled,
    selected_control, typography,
};

pub(crate) const SOURCE_SEPARATOR: &str = " · ";

const FINISHED_TASK_RETENTION: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskFollowUp {
    Retry,
    Resume,
}

pub(crate) fn generation_task_type(task_type: TaskType) -> bool {
    matches!(
        task_type,
        TaskType::ImageGeneration
            | TaskType::VideoGeneration
            | TaskType::AudioGeneration
            | TaskType::Other
    )
}

pub(crate) fn generation_task_action(state: &TaskState, task_type: TaskType) -> bool {
    matches!(state, TaskState::ResultUnknown(_)) && generation_task_type(task_type)
}

pub(crate) fn task_result_unknown_accepted(state: &TaskState) -> bool {
    match state {
        TaskState::ResultUnknown(error) => error
            .params()
            .get("remote_id")
            .is_some_and(|value| match value {
                app::ParamValue::Text(text) => !text.trim().is_empty(),
                _ => false,
            }),
        _ => false,
    }
}

pub(crate) fn task_result_unknown_detail(
    state: &TaskState,
    task_type: TaskType,
) -> Option<String> {
    if !generation_task_action(state, task_type) {
        return None;
    }
    let key = if task_result_unknown_accepted(state) {
        "tasks.detail.result_unknown_accepted"
    } else {
        "tasks.detail.result_unknown_not_accepted"
    };
    Some(t!(key).into_owned())
}

pub(crate) fn task_generation_title(task: &TaskSnapshot) -> Option<String> {
    let type_label = task_type_label(task.task_type());
    let name = task.name().trim();
    let label = if !name.is_empty() && name != type_label {
        name.to_owned()
    } else if let Some(label) = task
        .source()
        .node_label()
        .map(str::trim)
        .filter(|label| !label.is_empty())
    {
        label.to_owned()
    } else {
        task.source().node()?.as_str().to_owned()
    };
    Some(format!("{type_label}{SOURCE_SEPARATOR}{label}"))
}

pub(crate) fn task_project_directory(
    task: &TaskSnapshot,
    current: Option<&app::ProjectSummary>,
    projects: &[app::ProjectSummary],
) -> Option<PathBuf> {
    let name = task.source().project_name()?.trim();
    if name.is_empty() {
        return None;
    }
    if let Some(current) = current
        && current.name() == name
    {
        return Some(current.directory().to_path_buf());
    }
    projects
        .iter()
        .find(|project| project.name() == name)
        .map(|project| project.directory().to_path_buf())
}

fn task_follow_up(state: &TaskState, task_type: TaskType, retryable: bool) -> Option<TaskFollowUp> {
    match state {
        TaskState::ResultUnknown(_)
            if resumable_generation(task_type) && task_result_unknown_accepted(state) =>
        {
            Some(TaskFollowUp::Resume)
        }
        TaskState::Failed(_) | TaskState::Interrupted if retryable => Some(TaskFollowUp::Retry),
        TaskState::Queued
        | TaskState::Running
        | TaskState::Succeeded
        | TaskState::Cancelled
        | TaskState::ResultUnknown(_)
        | TaskState::Failed(_)
        | TaskState::Interrupted => None,
        _ => None,
    }
}

fn resumable_generation(task_type: TaskType) -> bool {
    generation_task_type(task_type)
}

fn resume_available(
    follow_up: Option<TaskFollowUp>,
    task_project: Option<u64>,
    open_project: Option<u64>,
) -> bool {
    follow_up == Some(TaskFollowUp::Resume)
        && task_project.is_some_and(|project| Some(project) == open_project)
}

#[derive(Clone, Copy)]
struct TaskRowPlacement {
    queue_position: Option<u32>,
    last: bool,
}

#[derive(Clone, Copy)]
struct TaskActionState<'a> {
    cancelling: &'a HashSet<TaskId>,
    retried: &'a HashSet<TaskId>,
    resuming: &'a HashSet<TaskId>,
    dismissing: &'a HashSet<TaskId>,
    still_unknown: &'a HashSet<TaskId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskGroup {
    Active,
    Recent,
}

struct GroupedTask {
    task: TaskSnapshot,
    queue_position: Option<u32>,
}

#[derive(Default)]
struct TaskGroups {
    active: Vec<GroupedTask>,
    recent: Vec<GroupedTask>,
}

impl TaskGroups {
    fn has_clearable(&self) -> bool {
        self.recent.iter().any(|row| is_clearable(row.task.state()))
    }
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct TaskCenterButton {
    id: ElementId,
    count: usize,
    attention: bool,
    open: bool,
    icon_only: bool,
    focus_handle: Option<FocusHandle>,
    on_click: Option<Rc<ClickHandler>>,
}

impl TaskCenterButton {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            count: 0,
            attention: false,
            open: false,
            icon_only: false,
            focus_handle: None,
            on_click: None,
        }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    pub fn attention(mut self, attention: bool) -> Self {
        self.attention = attention;
        self
    }

    pub fn icon_only(mut self, icon_only: bool) -> Self {
        self.icon_only = icon_only;
        self
    }

    pub fn focus_handle(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Selectable for TaskCenterButton {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl RenderOnce for TaskCenterButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let compact = scaled(theme.style.layout.workspace_status_bar_height, cx);
        let label = t!("tasks.entry").into_owned();
        let description = if self.attention {
            format!("{label} · {}", t!("home.activity.needs_attention"))
        } else {
            label.clone()
        };
        let open = self.open;
        let button = action_button(self.id, true, cx)
            .ghost()
            .icon(Icon::new(concept(Concept::Tasks)))
            .accessibility_label(description.clone())
            .tooltip(description)
            .h(compact)
            .when(self.icon_only, |button| button.min_w(compact).px_0())
            .when(!self.icon_only, |button| button.label(label))
            .when_some(self.focus_handle.as_ref(), |button, focus| {
                button.track_focus(focus)
            })
            .when(self.count > 0, |button| {
                button.child(CountBadge::new(self.count).id("task-center-count"))
            })
            .when(self.attention, |button| {
                button.child(StatusDot::new(StatusTone::Warning))
            });
        let button = if let Some(handler) = self.on_click {
            button.on_click(move |event, window, cx| handler(event, window, cx))
        } else {
            button
        };
        selected_control(button, open, cx)
    }
}

pub struct TaskCenterPopover {
    app_state: Entity<AppState>,
    open: bool,
    icon_only_trigger: bool,
    trigger_focus: FocusHandle,
    finished_at: HashMap<TaskId, Instant>,
    cancelling: HashSet<TaskId>,
    retried: HashSet<TaskId>,
    resuming: HashSet<TaskId>,
    dismissing: HashSet<TaskId>,
    still_unknown: HashSet<TaskId>,
    row_focus: HashMap<TaskId, FocusHandle>,
    prune_task: Option<Task<()>>,
    elapsed_ticker: SecondTicker,
    _subscription: Subscription,
    _release_subscription: Subscription,
}

impl TaskCenterPopover {
    pub fn new(app_state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::TasksUpdated | AppStateEvent::SnapshotReplaced
            ) {
                this.sync_tasks(cx);
                cx.notify();
            }
        });
        let release_subscription = cx.on_release(|this, _| this.elapsed_ticker.stop());
        let mut this = Self {
            app_state,
            open: false,
            icon_only_trigger: false,
            trigger_focus: cx.focus_handle(),
            finished_at: HashMap::new(),
            cancelling: HashSet::new(),
            retried: HashSet::new(),
            resuming: HashSet::new(),
            dismissing: HashSet::new(),
            still_unknown: HashSet::new(),
            row_focus: HashMap::new(),
            prune_task: None,
            elapsed_ticker: SecondTicker::new(),
            _subscription: subscription,
            _release_subscription: release_subscription,
        };
        this.sync_tasks(cx);
        this
    }

    pub fn icon_only_trigger(mut self, icon_only: bool) -> Self {
        self.icon_only_trigger = icon_only;
        self
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.trigger_focus
    }

    fn visible_tasks(&self, cx: &App) -> Vec<TaskSnapshot> {
        let now = cx.background_executor().now();
        self.app_state
            .read(cx)
            .tasks()
            .iter()
            .filter(|task| {
                !is_terminal(task.state())
                    || self
                        .finished_at
                        .get(task.id())
                        .is_some_and(|finished| finished_within_retention(*finished, now))
            })
            .cloned()
            .collect()
    }

    fn sync_tasks(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let tasks = self.app_state.read(cx).tasks().to_vec();
        let live: HashSet<TaskId> = tasks.iter().map(|task| task.id().clone()).collect();
        self.finished_at.retain(|id, _| live.contains(id));
        for task in &tasks {
            if is_terminal(task.state()) {
                self.finished_at.entry(task.id().clone()).or_insert(now);
            } else {
                self.finished_at.remove(task.id());
            }
        }
        self.cancelling.retain(|id| live.contains(id));
        for task in &tasks {
            if task.cancellation_requested() || is_terminal(task.state()) {
                self.cancelling.remove(task.id());
            }
        }
        self.retried.retain(|id| live.contains(id));
        self.resuming.retain(|id| live.contains(id));
        self.dismissing.retain(|id| live.contains(id));
        self.still_unknown.retain(|id| live.contains(id));
        self.row_focus.retain(|id, _| live.contains(id));
        for task in &tasks {
            if generation_task_action(task.state(), task.task_type()) {
                self.row_focus
                    .entry(task.id().clone())
                    .or_insert_with(|| cx.focus_handle());
            }
        }
        self.schedule_prune(cx);
        self.schedule_elapsed_tick(cx);
    }

    fn schedule_prune(&mut self, cx: &mut Context<Self>) {
        self.prune_task = None;
        let now = cx.background_executor().now();
        self.finished_at
            .retain(|_, finished| finished_within_retention(*finished, now));
        let deadline = self
            .finished_at
            .values()
            .map(|finished| *finished + FINISHED_TASK_RETENTION)
            .filter(|deadline| *deadline > now)
            .min();
        let Some(deadline) = deadline else {
            return;
        };
        let wait = deadline.saturating_duration_since(now);
        self.prune_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            if let Err(error) = this.update(cx, |this, cx| {
                this.schedule_prune(cx);
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "task center closed before retention prune");
            }
        }));
    }

    fn earliest_elapsed_task_start(&self, now: Instant, cx: &App) -> Option<Instant> {
        if !self.open {
            return None;
        }
        self.visible_tasks(cx)
            .iter()
            .filter(|task| matches!(task.state(), TaskState::Running))
            .filter_map(|task| now.checked_sub(task.elapsed(now)))
            .min()
    }

    fn schedule_elapsed_tick(&mut self, cx: &mut Context<Self>) {
        let earliest_start = self.earliest_elapsed_task_start(cx.background_executor().now(), cx);
        let ticker = self.elapsed_ticker.clone();
        ticker.sync(earliest_start, cx, |popover, cx| {
            let earliest_start =
                popover.earliest_elapsed_task_start(cx.background_executor().now(), cx);
            if earliest_start.is_some() {
                cx.notify();
            }
            earliest_start
        });
    }

    fn request_cancel(&mut self, id: TaskId, cx: &mut Context<Self>) {
        if self.cancelling.contains(&id) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        match handle.cancel(&id) {
            Ok(()) => {
                self.cancelling.insert(id);
                cx.notify();
            }
            Err(error) => ErrorCenter::report("tasks.cancel", error, cx),
        }
    }

    fn request_retry(&mut self, id: TaskId, cx: &mut Context<Self>) {
        if self.retried.contains(&id) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        match handle.retry(&id) {
            Ok(_) => {
                self.retried.insert(id);
                self.schedule_elapsed_tick(cx);
                cx.notify();
            }
            Err(error) => ErrorCenter::report("tasks.retry", error, cx),
        }
    }

    fn request_resume(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.resuming.contains(&id) {
            return;
        }
        self.still_unknown.remove(&id);
        let handle = self.app_state.read(cx).handle().clone();
        match handle.resume_semantic_generation(id.clone()) {
            Ok(task) => {
                self.resuming.insert(id.clone());
                self.schedule_elapsed_tick(cx);
                cx.notify();
                let view = cx.weak_entity();
                let receiver = run_task(Ok(task));
                cx.spawn_in(window, async move |_this, cx| {
                    let result = receiver
                        .await
                        .unwrap_or_else(|_| Err(runtime_unavailable()));
                    let applied = cx.update(|window, cx| {
                        let Some(view) = view.upgrade() else {
                            return;
                        };
                        view.update(cx, |this, cx| {
                            this.resuming.remove(&id);
                            match result {
                                Ok(candidates) => {
                                    this.still_unknown.remove(&id);
                                    let message = if candidates.is_empty() {
                                        t!("tasks.notice.resume_empty")
                                    } else {
                                        t!("tasks.notice.resumed")
                                    };
                                    Toast::info(message).push(window, cx);
                                }
                                Err(error)
                                    if error.code().as_str() == "providers.result_unknown" =>
                                {
                                    this.still_unknown.insert(id.clone());
                                }
                                Err(error) => ErrorCenter::report("tasks.resume", error, cx),
                            }
                            cx.notify();
                        });
                    });
                    if let Err(error) = applied {
                        logging::warn!(reason = ?error, "task resume window unavailable");
                    }
                })
                .detach();
            }
            Err(error) => ErrorCenter::report("tasks.resume", error, cx),
        }
    }

    fn request_dismiss(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismissing.contains(&id) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.dismissing.insert(id.clone());
        self.still_unknown.remove(&id);
        cx.notify();
        let view = cx.weak_entity();
        cx.spawn_in(window, async move |_this, cx| {
            let result = handle.dismiss_generation_task(id.clone()).await;
            let applied = cx.update(|_window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.update(cx, |this, cx| {
                    this.dismissing.remove(&id);
                    if let Err(error) = result {
                        ErrorCenter::report("tasks.dismiss", error, cx);
                    }
                    cx.notify();
                });
            });
            if let Err(error) = applied {
                logging::warn!(reason = ?error, "task dismiss window unavailable");
            }
        })
        .detach();
    }

    fn open_generation_task(
        &mut self,
        id: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_state = self.app_state.clone();
        let task = app_state
            .read(cx)
            .tasks()
            .iter()
            .find(|task| task.id() == &id)
            .cloned();
        let Some(task) = task else {
            return;
        };
        let Some(node) = task.source().node().cloned() else {
            return;
        };
        let directory = task_project_directory(
            &task,
            app_state.read(cx).project(),
            app_state.read(cx).projects(),
        );
        app_state.update(cx, |state, cx| {
            state.request_generation_node(directory, node, cx);
        });
        self.open = false;
        self.trigger_focus.focus(window, cx);
        self.schedule_elapsed_tick(cx);
        cx.notify();
    }
}

impl Render for TaskCenterPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = self.visible_tasks(cx);
        let active = tasks.iter().filter(|task| is_active(task.state())).count();
        let attention = tasks.iter().any(|task| needs_attention(task.state()));
        let cancelling = self.cancelling.clone();
        let retried = self.retried.clone();
        let resuming = self.resuming.clone();
        let dismissing = self.dismissing.clone();
        let still_unknown = self.still_unknown.clone();
        let row_focus = self.row_focus.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let weak = cx.weak_entity();
        let open_weak = weak.clone();
        let close_weak = weak.clone();
        let list_scroll = persistent_scroll_handle("task-center-list-scroll", window, cx);
        let trigger = TaskCenterButton::new("task-center-trigger")
            .count(active)
            .attention(attention)
            .icon_only(self.icon_only_trigger)
            .focus_handle(self.focus_handle())
            .selected(self.open);
        let trigger_gap = cx.global::<AppTheme>().style.space.control_gap;
        Popover::new("task-center-popover")
            .appearance(false)
            .overlay_closable(true)
            .anchor(Anchor::BottomLeft)
            .offset(trigger_gap)
            .open(self.open)
            .trigger(trigger)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                if let Err(error) = open_weak.update(cx, |this, cx| {
                    this.open = open;
                    this.schedule_elapsed_tick(cx);
                    cx.notify();
                }) {
                    logging::debug!(reason = ?error, "task center closed before open change");
                }
            })
            .content(move |_, window, cx| {
                render_panel(
                    tasks.clone(),
                    TaskActionState {
                        cancelling: &cancelling,
                        retried: &retried,
                        resuming: &resuming,
                        dismissing: &dismissing,
                        still_unknown: &still_unknown,
                    },
                    row_focus.clone(),
                    handle.clone(),
                    close_weak.clone(),
                    window,
                    cx,
                    list_scroll.clone(),
                )
            })
    }
}

fn render_panel(
    tasks: Vec<TaskSnapshot>,
    actions: TaskActionState<'_>,
    row_focus: HashMap<TaskId, FocusHandle>,
    handle: app::AppHandle,
    weak: WeakEntity<TaskCenterPopover>,
    window: &mut Window,
    cx: &App,
    list_scroll: ScrollHandle,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let style = &theme.style;
    let colors = &theme.colors;
    let size = style.default_size;
    let groups = group_tasks(&tasks);
    let active_count = groups.active.len();
    let recent_count = groups.recent.len();
    let can_clear = groups.has_clearable();
    let active_rows = groups
        .active
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let placement = TaskRowPlacement {
                queue_position: row.queue_position,
                last: index + 1 == active_count,
            };
            render_row(
                &row.task,
                placement,
                actions,
                row_focus.get(row.task.id()),
                &handle,
                &weak,
                cx,
            )
        })
        .collect::<Vec<_>>();
    let recent_rows = groups
        .recent
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let placement = TaskRowPlacement {
                queue_position: row.queue_position,
                last: index + 1 == recent_count,
            };
            render_row(
                &row.task,
                placement,
                actions,
                row_focus.get(row.task.id()),
                &handle,
                &weak,
                cx,
            )
        })
        .collect::<Vec<_>>();
    let close_weak = weak.clone();
    let close = IconButton::new(
        "task-center-close",
        concept(Concept::Close),
        t!("shell.action.close"),
    )
    .with_size(Size::Small)
    .on_click(move |_, window, cx| {
        if let Err(error) = close_weak.update(cx, |this, cx| {
            this.open = false;
            this.trigger_focus.focus(window, cx);
            this.schedule_elapsed_tick(cx);
            cx.notify();
        }) {
            logging::debug!(reason = ?error, "task center closed before close");
        }
    });
    let clear_handle = handle.clone();
    let clear = action_button_sized("task-center-clear-completed", can_clear, Size::Small, cx)
        .ghost()
        .label(t!("tasks.action.clear_completed"))
        .on_click(move |_, _, _| {
            let count = clear_handle.clear_finished_tasks();
            logging::debug!(count, "task center clear completed");
        });
    let header = h_flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(style.space.control_gap)
        .px(style.space.panel_padding)
        .py(style.space.control_gap)
        .border_b(style.border.divider_width)
        .border_color(colors.border.subtle)
        .child(
            h_flex()
                .items_center()
                .gap(style.space.control_gap)
                .child(
                    typography(div(), TypographyRole::PanelTitle, size, cx)
                        .child(t!("tasks.title").into_owned()),
                )
                .when(active_count > 0, |row| {
                    row.child(CountBadge::new(active_count).id("task-center-active-count"))
                }),
        )
        .child(
            h_flex()
                .items_center()
                .gap(style.space.control_gap)
                .child(clear)
                .child(close),
        );
    let list_content = v_flex()
        .id("task-center-list")
        .size_full()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(&list_scroll)
        .on_scroll({
            let list_scroll = list_scroll.clone();
            move |event, window, cx| contain_vertical_scroll(&list_scroll, event, window, cx)
        })
        .p(style.space.panel_padding)
        .gap(style.space.control_gap)
        .when(active_count > 0, move |list| {
            list.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .children(active_rows),
            )
        })
        .when(active_count > 0 && recent_count > 0, |list| {
            list.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .h(style.border.divider_width)
                    .bg(theme.border_hairline()),
            )
        })
        .when(recent_count > 0, move |list| {
            list.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .children(recent_rows),
            )
        })
        .when(active_count == 0 && recent_count == 0, |list| {
            list.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(colors.text.muted)
                    .child(t!("tasks.empty").into_owned()),
            )
        });
    let list = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(list_content)
        .child(
            Scrollbar::vertical(&list_scroll)
                .id("task-center-list-scrollbar")
                .mode(ScrollbarMode::Hover),
        );
    let viewport = window.viewport_size();
    v_flex()
        .id("task-center-panel")
        .w(popover_width(theme, viewport.width))
        .max_h(popover_max_height(theme, viewport.height))
        .overflow_hidden()
        .bg(colors.surface.raised)
        .border(style.border.width)
        .border_color(colors.border.default)
        .rounded(style.radius.overlay)
        .shadow(theme.floating_shadow(Elevation::Popover))
        .child(header)
        .child(list)
        .into_any_element()
}

fn task_group(state: &TaskState) -> TaskGroup {
    if is_active(state) {
        TaskGroup::Active
    } else {
        TaskGroup::Recent
    }
}

fn group_tasks(tasks: &[TaskSnapshot]) -> TaskGroups {
    let mut queued = 0_u32;
    let mut groups = TaskGroups::default();
    for task in tasks {
        let queue_position = if matches!(task.state(), TaskState::Queued) {
            queued += 1;
            Some(queued)
        } else {
            None
        };
        let row = GroupedTask {
            task: task.clone(),
            queue_position,
        };
        match task_group(task.state()) {
            TaskGroup::Active => groups.active.push(row),
            TaskGroup::Recent => groups.recent.push(row),
        }
    }
    groups
}

fn popover_width(theme: &AppTheme, viewport_width: Pixels) -> Pixels {
    let layout = &theme.style.layout;
    (viewport_width - layout.overlay_edge_margin * 2.).clamp(Pixels::ZERO, layout.dialog_sm)
}

fn popover_max_height(theme: &AppTheme, viewport_height: Pixels) -> Pixels {
    let layout = &theme.style.layout;
    let budget = (viewport_height * 0.65).min(viewport_height - layout.overlay_edge_margin * 2.);
    budget.clamp(Pixels::ZERO, layout.dialog_lg)
}

fn task_elapsed_label(state: &TaskState, elapsed: Duration) -> Option<String> {
    if matches!(state, TaskState::Queued) {
        None
    } else {
        Some(format::elapsed(elapsed))
    }
}

fn render_row(
    task: &TaskSnapshot,
    placement: TaskRowPlacement,
    actions: TaskActionState<'_>,
    focus_handle: Option<&FocusHandle>,
    handle: &app::AppHandle,
    weak: &WeakEntity<TaskCenterPopover>,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let style = &theme.style;
    let colors = &theme.colors;
    let size = style.default_size;
    let metrics = style.size_metrics(size);
    let id = task.id().clone();
    let (tone, state_label) = task_status(task.state(), placement.queue_position, cx);
    let icon = task_type_icon(task.task_type());
    let generation_action = generation_task_action(task.state(), task.task_type());
    let title = task_identity_title(task);
    let tooltip = title.clone();
    let active = is_active(task.state());
    let stage = active
        .then(|| task_phase_label(task, &title, &state_label))
        .flatten();
    let source = task_source_detail(task, &title).filter(|source| !source.is_empty());
    let mut status_tooltip_parts = vec![state_label.clone()];
    if let Some(stage) = stage.as_ref() {
        status_tooltip_parts.push(stage.clone());
    }
    if let Some(source) = source.as_ref() {
        status_tooltip_parts.push(source.clone());
    }
    let status_tooltip = status_tooltip_parts.join(SOURCE_SEPARATOR);
    let failure_reason = task_failure_reason(task.state());
    let result_detail = task_result_unknown_detail(task.state(), task.task_type());
    let still_unknown_note = actions
        .still_unknown
        .contains(&id)
        .then(|| t!("tasks.note.still_unknown").into_owned());
    let elapsed = task_elapsed_label(task.state(), task.elapsed(cx.background_executor().now()));
    let requesting_cancel = actions.cancelling.contains(&id) || task.cancellation_requested();
    let cancel_label = if requesting_cancel {
        t!("tasks.action.cancelling")
    } else {
        t!("shell.action.cancel")
    }
    .into_owned();
    let cancel_weak = weak.clone();
    let cancel_id = id.clone();
    let cancel = action_button_sized(
        SharedString::from(format!("task-center-cancel-{id}")),
        active && !requesting_cancel,
        Size::Small,
        cx,
    )
    .ghost()
    .label(cancel_label)
    .on_click(move |_, _, cx| {
        if let Err(error) = cancel_weak.update(cx, |this, cx| {
            this.request_cancel(cancel_id.clone(), cx);
        }) {
            logging::debug!(reason = ?error, "task center closed before cancel");
        }
    });
    let follow_up = task_follow_up(task.state(), task.task_type(), task.retryable());
    let can_resume = resume_available(
        follow_up,
        task.source().project_id(),
        handle.open_project_id(),
    );
    let retry =
        (follow_up == Some(TaskFollowUp::Retry) && !actions.retried.contains(&id)).then(|| {
            let retry_weak = weak.clone();
            let retry_id = id.clone();
            action_button_sized(
                SharedString::from(format!("task-center-retry-{id}")),
                true,
                Size::Small,
                cx,
            )
            .label(t!("tasks.action.retry"))
            .on_click(move |_, _, cx| {
                if let Err(error) = retry_weak.update(cx, |this, cx| {
                    this.request_retry(retry_id.clone(), cx);
                }) {
                    logging::debug!(reason = ?error, "task center closed before retry");
                }
            })
        });
    let check_tooltip = t!("tasks.tooltip.check_again").into_owned();
    let resume = can_resume.then(|| {
        let resume_weak = weak.clone();
        let resume_id = id.clone();
        let resuming = actions.resuming.contains(&id);
        let label = if resuming {
            t!("tasks.action.checking")
        } else {
            t!("tasks.action.check_again")
        };
        action_button_sized(
            SharedString::from(format!("task-center-check-again-{id}")),
            !resuming,
            Size::Small,
            cx,
        )
        .label(label)
        .tooltip(check_tooltip)
        .on_click(move |_, window, cx| {
            if let Err(error) = resume_weak.update(cx, |this, cx| {
                this.request_resume(resume_id.clone(), window, cx);
            }) {
                logging::debug!(reason = ?error, "task center closed before resume");
            }
        })
    });
    let dismiss = generation_action.then(|| {
        let dismiss_weak = weak.clone();
        let dismiss_id = id.clone();
        let dismissing = actions.dismissing.contains(&id);
        let label = if dismissing {
            t!("tasks.action.dismissing")
        } else {
            t!("tasks.action.dismiss")
        };
        action_button_sized(
            SharedString::from(format!("task-center-dismiss-{id}")),
            !dismissing,
            Size::Small,
            cx,
        )
        .ghost()
        .label(label)
        .tooltip(t!("tasks.tooltip.dismiss").into_owned())
        .on_click(move |_, window, cx| {
            if let Err(error) = dismiss_weak.update(cx, |this, cx| {
                this.request_dismiss(dismiss_id.clone(), window, cx);
            }) {
                logging::debug!(reason = ?error, "task center closed before dismiss");
            }
        })
    });
    let open = open_action_available(task, handle.open_project_id()).then(|| {
        let open_handle = handle.clone();
        let open_id = id.clone();
        action_button_sized(
            SharedString::from(format!("task-center-open-{id}")),
            true,
            Size::Small,
            cx,
        )
        .label(t!("tasks.action.open_result"))
        .on_click(move |_, window, cx| {
            open_task_result(&open_handle, &open_id, window, cx);
        })
    });
    let percent = task_progress_percent(task.state(), task.progress());
    let progress_label = title.clone();
    let hover = theme.state_layer(theme.transparent(), Interaction::Hover);
    let pressed = theme.state_layer(theme.transparent(), Interaction::Pressed);
    let focus_ring = theme.focus_ring(FocusRingPlacement::Inset, theme.transparent());
    let open_click: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)> = Rc::new({
        let weak = weak.clone();
        let id = id.clone();
        move |_, window, cx| {
            if let Err(error) = weak.update(cx, |this, cx| {
                this.open_generation_task(id.clone(), window, cx)
            }) {
                logging::debug!(reason = ?error, "task center closed before open node");
            }
        }
    });
    let open_key: Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)> = Rc::new({
        let weak = weak.clone();
        let id = id.clone();
        let focus = focus_handle.cloned();
        move |event, window, cx| {
            let Some(focus) = focus.as_ref() else {
                return;
            };
            if event.is_held
                || !focus.is_focused(window)
                || event.keystroke.modifiers.modified()
                || !matches!(event.keystroke.key.as_str(), "enter" | "space")
            {
                return;
            }
            if let Err(error) = weak.update(cx, |this, cx| {
                this.open_generation_task(id.clone(), window, cx)
            }) {
                logging::debug!(reason = ?error, "task center closed before open node");
            }
            cx.stop_propagation();
        }
    });
    let accessible_label = match result_detail.as_ref() {
        Some(detail) => format!("{title}{SOURCE_SEPARATOR}{detail}"),
        None => title.clone(),
    };
    v_flex()
        .id(SharedString::from(format!("task-center-row-{id}")))
        .w_full()
        .gap(style.space.control_gap)
        .py(style.space.control_gap)
        .when(!placement.last, |row| {
            row.border_b(style.border.divider_width)
                .border_color(colors.border.subtle)
        })
        .when(generation_action, |row| {
            row.role(Role::Button)
                .aria_label(SharedString::from(accessible_label))
                .rounded(style.radius.sm)
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(pressed))
                .when_some(focus_handle.cloned(), |row, focus| {
                    let focus_ring = focus_ring.clone();
                    row.track_focus(&focus)
                        .tab_stop(true)
                        .focus_visible(move |style| style.shadow(focus_ring))
                })
                .on_click(move |event, window, cx| open_click(event, window, cx))
                .on_key_down(move |event, window, cx| open_key(event, window, cx))
        })
        .child(
            h_flex()
                .items_center()
                .gap(metrics.gap)
                .child(Icon::new(icon).with_size(metrics.icon).text_color(tone))
                .child(
                    typography(div().truncate(), TypographyRole::Control, size, cx)
                        .flex_1()
                        .min_w_0()
                        .id(SharedString::from(format!("task-center-title-{id}")))
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                        .child(title),
                )
                .when_some(elapsed, |row, elapsed| {
                    row.child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .flex_shrink_0()
                            .text_color(colors.text.muted)
                            .child(elapsed),
                    )
                }),
        )
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .pl(metrics.icon + metrics.gap)
                .gap(style.space.control_gap)
                .child(
                    h_flex()
                        .id(SharedString::from(format!("task-center-status-{id}")))
                        .w_full()
                        .items_center()
                        .min_w_0()
                        .tooltip(move |window, cx| {
                            Tooltip::new(status_tooltip.clone()).build(window, cx)
                        })
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .flex_shrink_0()
                                .text_color(tone)
                                .child(state_label),
                        )
                        .when_some(stage, |row, stage| {
                            row.child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .min_w_0()
                                    .text_color(colors.text.secondary)
                                    .child(format!("{SOURCE_SEPARATOR}{stage}")),
                            )
                        })
                        .when_some(source, |row, source| {
                            row.child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(colors.text.secondary)
                                    .child(format!("{SOURCE_SEPARATOR}{source}")),
                            )
                        }),
                )
                .when_some(result_detail, |body, detail| {
                    let tooltip = detail.clone();
                    body.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .id(SharedString::from(format!("task-center-detail-{id}")))
                            .text_color(colors.text.secondary)
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                            .child(detail),
                    )
                })
                .when_some(still_unknown_note, |body, note| {
                    body.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .id(SharedString::from(format!("task-center-still-unknown-{id}")))
                            .text_color(colors.status.warning)
                            .child(note),
                    )
                })
                .when_some(failure_reason, |body, reason| {
                    body.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(colors.status.danger)
                            .child(reason),
                    )
                })
                .when_some(percent, |body, percent| {
                    body.child(
                        h_flex()
                            .items_center()
                            .gap(metrics.gap)
                            .child(
                                div().flex_1().min_w_0().child(
                                    Progress::new(SharedString::from(format!(
                                        "task-center-progress-{id}"
                                    )))
                                    .small()
                                    .value(percent)
                                    .accessibility_label(progress_label),
                                ),
                            )
                            .child(
                                RollingNumber::new(
                                    ElementId::Name(format!("task-center-percentage-{id}").into()),
                                    format::percentage(percent.round() as u32),
                                )
                                .value(f64::from(percent))
                                .reserve(format::percentage(100))
                                .size(size)
                                .text_color(colors.text.muted),
                            ),
                    )
                }),
        )
        .when(
            active
                || retry.is_some()
                || resume.is_some()
                || dismiss.is_some()
                || open.is_some(),
            |row| {
                row.child(
                    h_flex()
                        .id(SharedString::from(format!("task-center-actions-{id}")))
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .gap(style.space.control_gap)
                        .pl(metrics.icon + metrics.gap)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .when(active, |actions| actions.child(cancel))
                        .when_some(retry, |actions, retry| actions.child(retry))
                        .when_some(resume, |actions, resume| actions.child(resume))
                        .when_some(dismiss, |actions, dismiss| actions.child(dismiss))
                        .when_some(open, |actions, open| actions.child(open)),
                )
            },
        )
        .into_any_element()
}

fn task_status(state: &TaskState, queue_position: Option<u32>, cx: &App) -> (Hsla, String) {
    let colors = &cx.global::<AppTheme>().colors;
    let tone = match state {
        TaskState::Queued | TaskState::Cancelled => colors.text.muted,
        TaskState::Running => colors.accent.default,
        TaskState::Succeeded => colors.status.success,
        TaskState::Failed(_) => colors.status.danger,
        TaskState::Interrupted | TaskState::ResultUnknown(_) => colors.status.warning,
        _ => colors.text.secondary,
    };
    (tone, task_state_label(state, queue_position))
}

pub(crate) fn task_state_label(state: &TaskState, queue_position: Option<u32>) -> String {
    match state {
        TaskState::Queued => match queue_position {
            Some(position) => t!("tasks.state.queued_position", position = position).into_owned(),
            None => t!("tasks.state.queued").into_owned(),
        },
        TaskState::Running => t!("tasks.state.running").into_owned(),
        TaskState::Succeeded => t!("tasks.state.succeeded").into_owned(),
        TaskState::Failed(_) => t!("tasks.state.failed").into_owned(),
        TaskState::Cancelled => t!("tasks.state.cancelled").into_owned(),
        TaskState::Interrupted => t!("tasks.state.interrupted").into_owned(),
        TaskState::ResultUnknown(_) => t!("tasks.state.result_unknown").into_owned(),
        _ => t!("tasks.state.unknown").into_owned(),
    }
}

pub(crate) fn task_failure_reason(state: &TaskState) -> Option<String> {
    match state {
        TaskState::Failed(error) => {
            let localized = localize_error(error);
            Some(match localized.external_quote {
                Some(quote) => format!("{} · “{quote}”", localized.message),
                None => localized.message,
            })
        }
        TaskState::Queued
        | TaskState::Running
        | TaskState::Succeeded
        | TaskState::Cancelled
        | TaskState::Interrupted
        | TaskState::ResultUnknown(_) => None,
        _ => None,
    }
}

fn task_type_icon(task_type: TaskType) -> ConceptIcon {
    let icon = match task_type {
        TaskType::ImageGeneration => Concept::Image,
        TaskType::VideoGeneration => Concept::Video,
        TaskType::AudioGeneration => Concept::Audio,
        TaskType::CanvasRun => Concept::Canvas,
        TaskType::AgentRun => Concept::Assistant,
        TaskType::AssetImport => Concept::AssetLibrary,
        TaskType::ProjectExport | TaskType::ProjectClone => Concept::Projects,
        TaskType::TextSearch | TaskType::TextReplace => Concept::Search,
        TaskType::Quote => Concept::Generate,
        TaskType::ProviderSetup => Concept::Model,
        TaskType::Update => Concept::Settings,
        TaskType::Other => Concept::Tasks,
        _ => Concept::Tasks,
    };
    concept(icon)
}

pub(crate) fn task_type_label(task_type: TaskType) -> String {
    let key = match task_type {
        TaskType::ImageGeneration => "tasks.type.image_generation",
        TaskType::VideoGeneration => "tasks.type.video_generation",
        TaskType::AudioGeneration => "tasks.type.audio_generation",
        TaskType::CanvasRun => "tasks.type.canvas_run",
        TaskType::AgentRun => "tasks.type.agent_run",
        TaskType::AssetImport => "tasks.type.asset_import",
        TaskType::ProjectExport => "tasks.type.project_export",
        TaskType::ProjectClone => "tasks.type.project_clone",
        TaskType::TextSearch => "tasks.type.text_search",
        TaskType::TextReplace => "tasks.type.text_replace",
        TaskType::Quote => "tasks.type.quote",
        TaskType::ProviderSetup => "tasks.type.provider_setup",
        TaskType::Update => "tasks.type.update",
        TaskType::Other => "tasks.type.other",
        _ => "tasks.type.other",
    };
    t!(key).into_owned()
}

fn task_source_parts(source: &TaskSource) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(project) = source.project_name().filter(|name| !name.is_empty()) {
        parts.push(project.to_owned());
    }
    if source.node().is_some() {
        let node = source
            .node_label()
            .filter(|label| !label.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| t!("tasks.source.node").into_owned());
        parts.push(node);
    }
    if let Some(asset) = source.asset() {
        let label = asset
            .as_str()
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| t!("tasks.source.asset_library").into_owned());
        parts.push(label);
    }
    parts
}

pub(crate) fn task_source_label(source: &TaskSource) -> Option<String> {
    let parts = task_source_parts(source);
    (!parts.is_empty()).then(|| parts.join(SOURCE_SEPARATOR))
}

fn source_detail_label(identity: &str, source: &TaskSource) -> Option<String> {
    let identity_parts = identity.split(SOURCE_SEPARATOR).collect::<Vec<_>>();
    let parts = task_source_parts(source)
        .into_iter()
        .filter(|part| !identity_parts.contains(&part.as_str()))
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join(SOURCE_SEPARATOR))
}

pub(crate) fn task_source_detail(task: &TaskSnapshot, identity: &str) -> Option<String> {
    source_detail_label(identity, task.source())
}

pub(crate) fn task_type_label_for_name(name: &str, task_type: TaskType) -> String {
    if task_type == TaskType::Other && name == "Semantic run" {
        t!("tasks.type.canvas_run").into_owned()
    } else {
        task_type_label(task_type)
    }
}

fn task_display_title(name: &str, task_type: TaskType, source: &TaskSource) -> String {
    let type_label = task_type_label_for_name(name, task_type);
    let name = name.trim();
    let generic_name =
        name == type_label || (task_type == TaskType::Other && name == "Semantic run");
    if !name.is_empty() && !generic_name {
        return format!("{type_label}{SOURCE_SEPARATOR}{name}");
    }
    match task_source_label(source).filter(|source| !source.is_empty()) {
        Some(source) => format!("{type_label}{SOURCE_SEPARATOR}{source}"),
        None => type_label,
    }
}

fn active_stage_label(state: &TaskState, progress: Option<&TaskProgress>) -> Option<String> {
    if !is_active(state) {
        return None;
    }
    let stage = localize_stage(progress?.stage()?);
    (!stage.is_empty()).then_some(stage)
}

pub(crate) fn task_identity_title(task: &TaskSnapshot) -> String {
    if generation_task_action(task.state(), task.task_type())
        && let Some(title) = task_generation_title(task)
    {
        return title;
    }
    let type_label = task_type_label_for_name(task.name(), task.task_type());
    let title = task_display_title(task.name(), task.task_type(), task.source());
    if title != type_label {
        return title;
    }
    if let Some(stage) = active_stage_label(task.state(), task.progress())
        && stage != title
    {
        return format!("{title}{SOURCE_SEPARATOR}{stage}");
    }
    title
}

pub(crate) fn task_phase_label(
    task: &TaskSnapshot,
    identity: &str,
    state_label: &str,
) -> Option<String> {
    let stage = active_stage_label(task.state(), task.progress())?;
    if stage == state_label {
        return None;
    }
    let identity_parts = identity.split(SOURCE_SEPARATOR).collect::<Vec<_>>();
    (!identity_parts.contains(&stage.as_str())).then_some(stage)
}

fn open_action_available(task: &TaskSnapshot, open_project_id: Option<u64>) -> bool {
    if !matches!(task.state(), TaskState::Succeeded) {
        return false;
    }
    let Some(result) = task.result() else {
        return false;
    };
    result_is_openable(result, task.source().project_id(), open_project_id)
}

fn result_is_openable(
    result: &TaskResult,
    task_project_id: Option<u64>,
    open_project_id: Option<u64>,
) -> bool {
    if result.is_empty() {
        return false;
    }
    let opens_project_files = result
        .media_items()
        .iter()
        .any(|media| matches!(media.path(), TaskResultPath::ProjectFile(_)));
    !opens_project_files || (task_project_id.is_some() && task_project_id == open_project_id)
}

fn task_media_items(result: &TaskResult) -> Vec<MediaItem> {
    result
        .media_items()
        .iter()
        .filter_map(|media| {
            let (source, path) = match media.path() {
                TaskResultPath::ProjectFile(path) => {
                    (MediaSource::ProjectFile(path.clone()), path.as_str())
                }
                TaskResultPath::Asset(path) => (MediaSource::Asset(path.clone()), path.as_str()),
                _ => return None,
            };
            let label = path.rsplit('/').next().filter(|name| !name.is_empty())?;
            Some(MediaItem::new(
                ElementId::Name(SharedString::from(format!("task-result-{path}"))),
                label.to_owned(),
                media.asset_type(),
                source,
            ))
        })
        .collect()
}

fn open_task_result(handle: &app::AppHandle, id: &TaskId, window: &mut Window, cx: &mut App) {
    let result = match handle.open_result(id) {
        Ok(result) => result,
        Err(error) => {
            ErrorCenter::report("tasks.open_result", error, cx);
            return;
        }
    };
    let Some(result) = result else {
        return;
    };
    let items = task_media_items(&result);
    if items.is_empty() {
        return;
    }
    match MediaViewer::open(handle.clone(), items, 0, None, window, cx) {
        ViewerOpenResult::HostUnavailable => {
            Toast::error(t!("tasks.error.viewer_unavailable").into_owned()).push(window, cx);
        }
        ViewerOpenResult::Opened | ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive => {}
    }
}

fn progress_percent(progress: &TaskProgress) -> Option<f32> {
    progress
        .fraction()
        .map(|fraction| (fraction * 100.0) as f32)
}

pub(crate) fn task_progress_percent(state: &TaskState, progress: Option<&TaskProgress>) -> Option<f32> {
    if !is_active(state) {
        return None;
    }
    progress.and_then(progress_percent)
}

fn is_active(state: &TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running)
}

fn is_clearable(state: &TaskState) -> bool {
    matches!(
        state,
        TaskState::Succeeded | TaskState::Failed(_) | TaskState::Cancelled | TaskState::Interrupted
    )
}

fn is_terminal(state: &TaskState) -> bool {
    matches!(
        state,
        TaskState::Succeeded
            | TaskState::Failed(_)
            | TaskState::Cancelled
            | TaskState::Interrupted
            | TaskState::ResultUnknown(_)
    )
}

fn needs_attention(state: &TaskState) -> bool {
    matches!(
        state,
        TaskState::Failed(_) | TaskState::Interrupted | TaskState::ResultUnknown(_)
    )
}

fn finished_within_retention(finished: Instant, now: Instant) -> bool {
    now.saturating_duration_since(finished) < FINISHED_TASK_RETENTION
}

#[cfg(test)]
mod tests {
    use super::{
        FINISHED_TASK_RETENTION, SOURCE_SEPARATOR, TaskCenterPopover, TaskFollowUp, TaskGroup,
        active_stage_label, finished_within_retention, generation_task_action, group_tasks,
        is_active, is_clearable, needs_attention, popover_max_height, popover_width,
        result_is_openable, resume_available, source_detail_label, task_display_title,
        task_elapsed_label, task_failure_reason, task_follow_up, task_generation_title, task_group,
        task_identity_title, task_phase_label, task_progress_percent, task_result_unknown_accepted,
        task_result_unknown_detail, task_source_label, task_state_label, task_type_icon,
        task_type_label, task_type_label_for_name,
    };
    use app::test_support::TestAppHarness;
    use app::{
        AppError, AssetPath, AssetType, ErrorCode, TaskId, TaskProgress, TaskResult,
        TaskResultMedia, TaskSource, TaskState, TaskType, WorkspacePath,
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Role,
        TestAppContext, px,
    };
    use gpui_kit::{Window, div};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use crate::design::TaskCenterButton;
    use crate::state::AppState;

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    struct IconOnlyTaskButtonHost;

    impl Render for IconOnlyTaskButtonHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(
                TaskCenterButton::new("task-button")
                    .count(3)
                    .attention(true)
                    .icon_only(true),
            )
        }
    }

    #[gpui_kit::test]
    fn icon_only_task_button_keeps_its_accessible_label(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        let (_, window) = cx.add_window_view(|_, _| IconOnlyTaskButtonHost);
        window.update(|window, cx| {
            window.render_frame(cx);
        });
        let button = window.update(|window, _| window.find("task-button"));
        assert_eq!(button.role(), Some(Role::Button));
        assert_eq!(button.label(), Some("Tasks · Needs attention"));
        let compact = theme().style.layout.workspace_status_bar_height;
        assert_eq!(button.bounds().size.height, compact);
        assert!(button.bounds().size.width > compact);
        assert!(button.visible());
    }

    #[gpui_kit::test]
    fn task_center_elapsed_ticker_refreshes_active_tasks_and_stops_idle(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(TestAppHarness::start())
            .expect("test app");
        harness.seed_snapshot_tasks();
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        cx.executor().advance_clock(Duration::from_secs(60));
        let state = cx.update(|cx| cx.new(|cx| AppState::new(harness.handle(), cx)));
        let popover = cx.update(|cx| cx.new(|cx| TaskCenterPopover::new(state.clone(), cx)));
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let _subscription = cx.update(|cx| {
            let notifications = notifications.clone();
            cx.observe(&popover, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        cx.update(|cx| {
            popover.update(cx, |popover, cx| {
                popover.open = true;
                popover.schedule_elapsed_tick(cx);
            });
        });
        notifications.set(0);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(notifications.get() >= 1);
        harness.clear_snapshot_tasks();
        cx.update(|cx| {
            state.update(cx, |state, cx| state.resync(cx));
        });
        cx.run_until_parked();
        notifications.set(0);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0);
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn task_types_map_to_their_concept_icons() {
        assert_eq!(
            task_type_icon(TaskType::ImageGeneration),
            super::concept(super::Concept::Image)
        );
        assert_eq!(
            task_type_icon(TaskType::CanvasRun),
            super::concept(super::Concept::Canvas)
        );
        assert_eq!(
            task_type_icon(TaskType::AgentRun),
            super::concept(super::Concept::Assistant)
        );
    }

    #[test]
    fn generic_task_titles_clarify_with_safe_source_context() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let type_label = task_type_label(TaskType::ProviderSetup);
        let source = TaskSource::project(7, "Launch");
        assert_eq!(
            task_display_title("", TaskType::ProviderSetup, &source),
            format!("{type_label}{SOURCE_SEPARATOR}Launch")
        );
        assert_eq!(
            task_display_title(&type_label, TaskType::ProviderSetup, &source),
            format!("{type_label}{SOURCE_SEPARATOR}Launch")
        );
        assert_eq!(
            task_display_title("Snapshot Provider", TaskType::ProviderSetup, &source),
            format!("{type_label}{SOURCE_SEPARATOR}Snapshot Provider")
        );
        assert_eq!(
            task_display_title("", TaskType::ProviderSetup, &TaskSource::default()),
            type_label
        );
        assert_eq!(
            task_type_label_for_name("Semantic run", TaskType::Other),
            rust_i18n::t!("tasks.type.canvas_run").into_owned()
        );
        assert_eq!(
            task_display_title("Semantic run", TaskType::Other, &source),
            format!(
                "{}{SOURCE_SEPARATOR}Launch",
                rust_i18n::t!("tasks.type.canvas_run")
            )
        );
    }

    #[test]
    fn stage_labels_belong_to_active_tasks_only() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let progress = TaskProgress::new(TaskId::new())
            .with_stage(app::StageCode::from_static("providers.downloading"));
        assert!(active_stage_label(&TaskState::Queued, Some(&progress)).is_some());
        assert!(active_stage_label(&TaskState::Running, Some(&progress)).is_some());
        assert_eq!(
            active_stage_label(&TaskState::Succeeded, Some(&progress)),
            None
        );
        let failed = TaskState::Failed(AppError::new(ErrorCode::from_static(
            "providers.task_failed",
        )));
        assert_eq!(active_stage_label(&failed, Some(&progress)), None);
    }

    #[test]
    fn source_context_omits_parts_already_in_the_task_identity() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let project = TaskSource::project(7, "Launch");
        assert_eq!(
            source_detail_label("Project search · query", &project).as_deref(),
            Some("Launch")
        );
        assert_eq!(source_detail_label("Provider setup · Launch", &project), None);
        let asset = TaskSource::default()
            .with_asset(AssetPath::parse("images/hero.png").expect("asset path"));
        assert_eq!(source_detail_label("Asset import · hero.png", &asset), None);
        let node = TaskSource::project(7, "Launch")
            .with_node(app::NodeId::parse("hero").expect("node id"))
            .with_node_label("Hero shot");
        assert_eq!(
            source_detail_label("Image generation · Hero shot", &node).as_deref(),
            Some("Launch")
        );
    }

    #[test]
    fn task_phase_labels_do_not_repeat_state_or_identity_text() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let (snapshot, _events) = harness.handle().subscribe();
        let running = snapshot
            .tasks()
            .iter()
            .find(|task| matches!(task.state(), TaskState::Running))
            .expect("running task");
        let identity = task_identity_title(running);
        let state_label = task_state_label(running.state(), None);
        let phase = task_phase_label(running, &identity, &state_label).expect("phase");
        assert_ne!(phase, state_label);
        assert!(!identity.split(SOURCE_SEPARATOR).any(|part| part == phase));
        assert_eq!(
            phase,
            crate::i18n::localize_stage(
                running
                    .progress()
                    .and_then(|progress| progress.stage())
                    .expect("stage")
            )
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn task_source_joins_project_node_and_asset_without_empty_parts() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(task_source_label(&TaskSource::default()), None);
        let source = TaskSource::project(7, "Launch");
        assert_eq!(task_source_label(&source).as_deref(), Some("Launch"));
        let source = source.with_asset(AssetPath::parse("images/hero.png").expect("asset path"));
        assert_eq!(
            task_source_label(&source).as_deref(),
            Some("Launch · hero.png")
        );
        let source = TaskSource::default().with_asset(AssetPath::root());
        assert_eq!(
            task_source_label(&source),
            Some(rust_i18n::t!("tasks.source.asset_library").to_string())
        );
    }

    #[test]
    fn task_type_labels_have_a_fallback_for_new_variants() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            task_type_label(TaskType::ImageGeneration),
            rust_i18n::t!("tasks.type.image_generation").into_owned()
        );
        assert_eq!(
            task_type_label(TaskType::Other),
            rust_i18n::t!("tasks.type.other").into_owned()
        );
    }

    #[test]
    fn finished_tasks_are_kept_for_ten_minutes() {
        let finished = Instant::now();
        assert!(finished_within_retention(finished, finished));
        assert!(finished_within_retention(
            finished,
            finished + Duration::from_secs(599)
        ));
        assert!(!finished_within_retention(
            finished,
            finished + FINISHED_TASK_RETENTION
        ));
        assert!(!finished_within_retention(
            finished,
            finished + Duration::from_secs(601)
        ));
    }

    #[test]
    fn only_queued_and_running_tasks_count_as_active() {
        let states = [
            TaskState::Queued,
            TaskState::Running,
            TaskState::Succeeded,
            TaskState::Cancelled,
        ];
        assert_eq!(states.iter().filter(|state| is_active(state)).count(), 2);
        assert!(!needs_attention(&TaskState::Succeeded));
        assert!(needs_attention(&TaskState::Interrupted));
        assert!(!is_active(&TaskState::Interrupted));
    }

    #[test]
    fn queued_tasks_show_their_queue_position() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            task_state_label(&TaskState::Queued, None),
            rust_i18n::t!("tasks.state.queued").into_owned()
        );
        assert_eq!(
            task_state_label(&TaskState::Queued, Some(2)),
            rust_i18n::t!("tasks.state.queued_position", position = 2).into_owned()
        );
    }

    #[test]
    fn failed_tasks_expose_their_localized_reason() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let error = AppError::new(ErrorCode::from_static("providers.task_failed"));
        assert_eq!(
            task_failure_reason(&TaskState::Failed(error.clone())),
            Some(crate::i18n::localize_error(&error).message)
        );
        assert_eq!(task_failure_reason(&TaskState::Running), None);
    }

    #[test]
    fn progress_bars_belong_to_active_tasks_only() {
        let progress = TaskProgress::new(TaskId::new()).with_fraction(0.5);
        let failed = TaskState::Failed(AppError::new(ErrorCode::from_static(
            "providers.task_failed",
        )));
        assert_eq!(
            task_progress_percent(&TaskState::Succeeded, Some(&progress)),
            None
        );
        assert_eq!(task_progress_percent(&failed, Some(&progress)), None);
        assert_eq!(
            task_progress_percent(&TaskState::Queued, Some(&progress)),
            Some(50.0)
        );
        assert_eq!(
            task_progress_percent(&TaskState::Running, Some(&progress)),
            Some(50.0)
        );
    }

    #[test]
    fn unknown_generation_tasks_check_again_only_with_remote_acceptance() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let unknown = TaskState::ResultUnknown(AppError::new(ErrorCode::from_static(
            "providers.result_unknown",
        )));
        assert!(!task_result_unknown_accepted(&unknown));
        assert_eq!(
            task_follow_up(&unknown, TaskType::ImageGeneration, false),
            None
        );
        assert_eq!(task_follow_up(&unknown, TaskType::VideoGeneration, false), None);
        assert_eq!(task_follow_up(&unknown, TaskType::Other, false), None);
        assert!(generation_task_action(&unknown, TaskType::ImageGeneration));
        assert!(generation_task_action(&unknown, TaskType::Other));
        let not_accepted =
            rust_i18n::t!("tasks.detail.result_unknown_not_accepted").into_owned();
        assert_eq!(
            task_result_unknown_detail(&unknown, TaskType::ImageGeneration).as_deref(),
            Some(not_accepted.as_str())
        );

        let accepted = TaskState::ResultUnknown(
            AppError::builder(ErrorCode::from_static("providers.result_unknown"))
                .param("remote_id", "job-1")
                .build(),
        );
        assert!(task_result_unknown_accepted(&accepted));
        assert_eq!(
            task_follow_up(&accepted, TaskType::ImageGeneration, false),
            Some(TaskFollowUp::Resume)
        );
        assert_eq!(
            task_follow_up(&accepted, TaskType::VideoGeneration, false),
            Some(TaskFollowUp::Resume)
        );
        assert_eq!(
            task_follow_up(&accepted, TaskType::AudioGeneration, false),
            Some(TaskFollowUp::Resume)
        );
        assert_eq!(
            task_follow_up(&accepted, TaskType::Other, true),
            Some(TaskFollowUp::Resume),
            "retryability never turns an unknown generation into a retry"
        );
        assert_eq!(
            task_follow_up(&accepted, TaskType::AgentRun, false),
            None
        );
        assert_eq!(
            task_follow_up(&accepted, TaskType::ProjectExport, false),
            None
        );
        let accepted_detail =
            rust_i18n::t!("tasks.detail.result_unknown_accepted").into_owned();
        assert_eq!(
            task_result_unknown_detail(&accepted, TaskType::ImageGeneration).as_deref(),
            Some(accepted_detail.as_str())
        );
        assert!(!generation_task_action(
            &TaskState::Succeeded,
            TaskType::ImageGeneration
        ));
        assert!(!generation_task_action(&accepted, TaskType::AgentRun));
        assert_eq!(task_result_unknown_detail(&accepted, TaskType::AgentRun), None);
    }

    #[test]
    fn task_center_snapshot_fixture_contains_both_review_states() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_task_center_snapshot_tasks();
        let (snapshot, _events) = harness.handle().subscribe();
        let accepted = snapshot
            .tasks()
            .iter()
            .find(|task| task.task_type() == TaskType::ImageGeneration)
            .expect("accepted review task");
        assert!(matches!(accepted.state(), TaskState::ResultUnknown(_)));
        assert!(task_result_unknown_accepted(accepted.state()));
        let unaccepted = snapshot
            .tasks()
            .iter()
            .find(|task| task.task_type() == TaskType::VideoGeneration)
            .expect("unaccepted review task");
        assert!(matches!(unaccepted.state(), TaskState::ResultUnknown(_)));
        assert!(!task_result_unknown_accepted(unaccepted.state()));
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn generation_task_titles_use_the_node_label() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let (snapshot, _events) = harness.handle().subscribe();
        let image = snapshot
            .tasks()
            .iter()
            .find(|task| task.task_type() == TaskType::ImageGeneration)
            .expect("image generation snapshot");
        assert_eq!(
            task_generation_title(image).as_deref(),
            Some("Image generation · Hero shot")
        );
        assert_eq!(image.source().node_label(), Some("Hero shot"));
        assert_eq!(
            image.source().node().map(|node| node.as_str()),
            Some("hero")
        );
        let video = snapshot
            .tasks()
            .iter()
            .find(|task| task.task_type() == TaskType::VideoGeneration)
            .expect("video generation snapshot");
        assert_eq!(
            task_generation_title(video).as_deref(),
            Some("Video generation · Opening shot")
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn resume_is_offered_only_for_the_open_task_project() {
        assert!(resume_available(
            Some(TaskFollowUp::Resume),
            Some(7),
            Some(7)
        ));
        assert!(!resume_available(
            Some(TaskFollowUp::Resume),
            Some(7),
            Some(8)
        ));
        assert!(!resume_available(Some(TaskFollowUp::Resume), Some(7), None));
        assert!(!resume_available(
            Some(TaskFollowUp::Retry),
            Some(7),
            Some(7)
        ));
        assert!(!resume_available(None, Some(7), Some(7)));
    }

    #[test]
    fn retry_stays_limited_to_failed_or_interrupted_tasks() {
        let failed = TaskState::Failed(AppError::new(ErrorCode::from_static(
            "providers.task_failed",
        )));
        assert_eq!(
            task_follow_up(&failed, TaskType::AssetImport, true),
            Some(TaskFollowUp::Retry)
        );
        assert_eq!(
            task_follow_up(&failed, TaskType::ImageGeneration, true),
            Some(TaskFollowUp::Retry),
            "a failed generation is retried rather than resumed"
        );
        assert_eq!(task_follow_up(&failed, TaskType::AssetImport, false), None);
        assert_eq!(
            task_follow_up(&TaskState::Interrupted, TaskType::AssetImport, true),
            Some(TaskFollowUp::Retry)
        );
        assert_eq!(
            task_follow_up(&TaskState::Succeeded, TaskType::ImageGeneration, false),
            None
        );
    }

    #[test]
    fn open_action_requires_the_task_project_for_project_files() {
        let asset = TaskResult::media(vec![TaskResultMedia::asset(
            AssetPath::parse("images/generated.png").expect("asset path"),
            AssetType::Image,
        )]);
        assert!(result_is_openable(&asset, None, None));
        assert!(result_is_openable(&asset, Some(1), None));
        assert!(result_is_openable(&asset, Some(1), Some(2)));

        let project_file = TaskResult::media(vec![TaskResultMedia::project_file(
            WorkspacePath::parse("images/generated.png").expect("workspace path"),
            AssetType::Image,
        )]);
        assert!(result_is_openable(&project_file, Some(1), Some(1)));
        assert!(!result_is_openable(&project_file, Some(1), Some(2)));
        assert!(!result_is_openable(&project_file, Some(1), None));
        assert!(!result_is_openable(&project_file, None, None));
        assert!(!result_is_openable(
            &TaskResult::default(),
            Some(1),
            Some(1)
        ));
    }

    #[test]
    fn task_states_split_into_active_and_recent_groups() {
        let error = AppError::new(ErrorCode::from_static("providers.task_failed"));
        assert_eq!(task_group(&TaskState::Queued), TaskGroup::Active);
        assert_eq!(task_group(&TaskState::Running), TaskGroup::Active);
        assert_eq!(task_group(&TaskState::Succeeded), TaskGroup::Recent);
        assert_eq!(task_group(&TaskState::Cancelled), TaskGroup::Recent);
        assert_eq!(task_group(&TaskState::Interrupted), TaskGroup::Recent);
        assert_eq!(
            task_group(&TaskState::Failed(error.clone())),
            TaskGroup::Recent
        );
        assert_eq!(
            task_group(&TaskState::ResultUnknown(error)),
            TaskGroup::Recent
        );
    }

    #[test]
    fn task_groups_keep_active_rows_ahead_of_recent_rows_in_their_original_order() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let (snapshot, _events) = harness.handle().subscribe();
        let groups = group_tasks(snapshot.tasks());
        assert_eq!(groups.active.len(), 3);
        assert_eq!(groups.recent.len(), 4);
        assert!(matches!(
            groups.active.first().map(|row| row.task.state()),
            Some(TaskState::Running)
        ));
        assert!(matches!(
            groups.active.get(1).map(|row| row.task.state()),
            Some(TaskState::Running)
        ));
        assert!(matches!(
            groups.active.get(2).map(|row| row.task.state()),
            Some(TaskState::Queued)
        ));
        assert_eq!(
            groups.active.get(2).and_then(|row| row.queue_position),
            Some(1)
        );
        assert!(matches!(
            groups.recent.first().map(|row| row.task.state()),
            Some(TaskState::Succeeded)
        ));
        assert!(matches!(
            groups.recent.get(1).map(|row| row.task.state()),
            Some(TaskState::Failed(_))
        ));
        assert!(matches!(
            groups.recent.get(2).map(|row| row.task.state()),
            Some(TaskState::ResultUnknown(_))
        ));
        assert!(matches!(
            groups.recent.get(3).map(|row| row.task.state()),
            Some(TaskState::ResultUnknown(_))
        ));
        assert!(groups.has_clearable());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn clear_completed_covers_finished_rows_but_keeps_result_review() {
        let error = AppError::new(ErrorCode::from_static("providers.result_unknown"));
        assert!(is_clearable(&TaskState::Succeeded));
        assert!(is_clearable(&TaskState::Cancelled));
        assert!(is_clearable(&TaskState::Interrupted));
        assert!(is_clearable(&TaskState::Failed(error.clone())));
        assert!(!is_clearable(&TaskState::Queued));
        assert!(!is_clearable(&TaskState::Running));
        assert!(!is_clearable(&TaskState::ResultUnknown(error)));
    }

    #[test]
    fn queued_tasks_hide_elapsed_and_sub_second_tasks_show_the_floor() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            task_elapsed_label(&TaskState::Queued, Duration::from_secs(5)),
            None
        );
        assert_eq!(
            task_elapsed_label(&TaskState::Succeeded, Duration::ZERO).as_deref(),
            Some("<1 s")
        );
        assert_eq!(
            task_elapsed_label(&TaskState::Running, Duration::from_secs(4)).as_deref(),
            Some("4 s")
        );
    }

    #[test]
    fn popover_bounds_follow_the_layout_tokens() {
        let theme = theme();
        let layout = &theme.style.layout;
        assert_eq!(popover_width(&theme, px(1280.)), layout.dialog_sm);
        assert_eq!(popover_max_height(&theme, px(1200.)), layout.dialog_lg);
        assert_eq!(
            popover_width(&theme, layout.dialog_sm),
            layout.dialog_sm - layout.overlay_edge_margin * 2.
        );
        assert_eq!(popover_max_height(&theme, px(700.)), px(700. * 0.65));
        assert_eq!(popover_max_height(&theme, px(0.)), px(0.));
    }
}
