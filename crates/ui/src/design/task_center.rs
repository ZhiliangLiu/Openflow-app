use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use app::{TaskId, TaskProgress, TaskSnapshot, TaskState};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Icon, IconName, Selectable, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, Entity, Hsla, IntoElement,
    ParentElement as _, Render, RenderOnce, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div, h_flex, v_flex,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::i18n::localize_stage;
use crate::state::{AppState, AppStateEvent, ErrorCenter};

use super::count_badge::CountBadge;
use super::{action_button, typography};

const FINISHED_TASK_RETENTION: Duration = Duration::from_secs(600);

#[derive(IntoElement)]
pub struct TaskCenterButton {
    id: ElementId,
    count: usize,
    attention: bool,
    open: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl TaskCenterButton {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            count: 0,
            attention: false,
            open: false,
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
        let label = t!("tasks.entry").into_owned();
        let button = action_button(self.id, true, cx)
            .ghost()
            .icon(Icon::new(IconName::Inbox))
            .label(label.clone())
            .accessibility_label(label)
            .selected(self.open)
            .when(self.count > 0, |button| {
                button.child(CountBadge::new(self.count).attention(self.attention))
            });
        if let Some(handler) = self.on_click {
            button.on_click(move |event, window, cx| handler(event, window, cx))
        } else {
            button
        }
    }
}

pub struct TaskCenterPopover {
    app_state: Entity<AppState>,
    open: bool,
    finished_at: HashMap<TaskId, Instant>,
    cancelling: HashSet<TaskId>,
    prune_task: Option<Task<()>>,
    _subscription: Subscription,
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
        let mut this = Self {
            app_state,
            open: false,
            finished_at: HashMap::new(),
            cancelling: HashSet::new(),
            prune_task: None,
            _subscription: subscription,
        };
        this.sync_tasks(cx);
        this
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
        self.schedule_prune(cx);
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
}

impl Render for TaskCenterPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = self.visible_tasks(cx);
        let active = tasks.iter().filter(|task| is_active(task.state())).count();
        let attention = tasks.iter().any(|task| needs_attention(task.state()));
        let cancelling = self.cancelling.clone();
        let weak = cx.weak_entity();
        let open_weak = weak.clone();
        let close_weak = weak.clone();
        let trigger = TaskCenterButton::new("task-center-trigger")
            .count(active)
            .attention(attention)
            .selected(self.open);
        Popover::new("task-center-popover")
            .appearance(false)
            .overlay_closable(true)
            .anchor(Anchor::BottomLeft)
            .open(self.open)
            .trigger(trigger)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                if let Err(error) = open_weak.update(cx, |this, cx| {
                    this.open = open;
                    cx.notify();
                }) {
                    logging::debug!(reason = ?error, "task center closed before open change");
                }
            })
            .content(move |_, window, cx| {
                render_panel(
                    tasks.clone(),
                    cancelling.clone(),
                    close_weak.clone(),
                    window,
                    cx,
                )
            })
    }
}

fn render_panel(
    tasks: Vec<TaskSnapshot>,
    cancelling: HashSet<TaskId>,
    weak: WeakEntity<TaskCenterPopover>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let style = &theme.style;
    let colors = &theme.colors;
    let size = style.default_size;
    let header = h_flex()
        .items_center()
        .justify_between()
        .gap(style.space.control_gap)
        .child(
            typography(div(), TypographyRole::PanelTitle, size, cx)
                .child(t!("tasks.title").into_owned()),
        );
    let rows = tasks.iter().enumerate().map(|(index, task)| {
        let last = index + 1 == tasks.len();
        render_row(task, &cancelling, &weak, last, cx)
    });
    v_flex()
        .id("task-center-panel")
        .w(style.layout.dialog_sm)
        .max_h(window.viewport_size().height * 0.7)
        .overflow_y_scroll()
        .gap(style.space.control_gap)
        .p(style.space.panel_padding)
        .bg(colors.surface.raised)
        .border(style.border.width)
        .border_color(colors.border.default)
        .rounded(style.radius.overlay)
        .shadow(theme.shadow(Elevation::Popover))
        .child(header)
        .when(tasks.is_empty(), |panel| {
            panel.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(colors.text.muted)
                    .child(t!("tasks.empty").into_owned()),
            )
        })
        .children(rows)
        .into_any_element()
}

fn render_row(
    task: &TaskSnapshot,
    cancelling: &HashSet<TaskId>,
    weak: &WeakEntity<TaskCenterPopover>,
    last: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let style = &theme.style;
    let colors = &theme.colors;
    let size = style.default_size;
    let metrics = style.size_metrics(size);
    let id = task.id().clone();
    let (icon, tone, state_label) = task_status(task.state(), cx);
    let title = task_title(task);
    let active = is_active(task.state());
    let requesting_cancel = cancelling.contains(&id) || task.cancellation_requested();
    let cancel_label = if requesting_cancel {
        t!("tasks.action.cancelling")
    } else {
        t!("shell.action.cancel")
    }
    .into_owned();
    let cancel_weak = weak.clone();
    let cancel_id = id.clone();
    let cancel = action_button(
        SharedString::from(format!("task-center-cancel-{id}")),
        active && !requesting_cancel,
        cx,
    )
    .ghost()
    .xsmall()
    .label(cancel_label)
    .on_click(move |_, _, cx| {
        if let Err(error) = cancel_weak.update(cx, |this, cx| {
            this.request_cancel(cancel_id.clone(), cx);
        }) {
            logging::debug!(reason = ?error, "task center closed before cancel");
        }
    });
    let percent = task.progress().and_then(progress_percent);
    let progress_label = title.clone();
    v_flex()
        .id(SharedString::from(format!("task-center-row-{id}")))
        .w_full()
        .gap(style.space.control_gap)
        .py(style.space.control_gap)
        .when(!last, |row| {
            row.border_b(style.border.divider_width)
                .border_color(colors.border.subtle)
        })
        .child(
            h_flex()
                .items_start()
                .gap(metrics.gap)
                .child(Icon::new(icon).with_size(metrics.icon).text_color(tone))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(style.space.control_gap)
                        .child(
                            typography(div().truncate(), TypographyRole::Control, size, cx)
                                .child(title),
                        )
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(colors.text.secondary)
                                .child(state_label),
                        )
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
                                        typography(div(), TypographyRole::Metadata, size, cx)
                                            .text_color(colors.text.muted)
                                            .child(t!(
                                                "tasks.progress.percent",
                                                percent = format!("{percent:.0}")
                                            )),
                                    ),
                            )
                        }),
                )
                .when(active, |row| row.child(cancel)),
        )
        .into_any_element()
}

fn task_status(state: &TaskState, cx: &App) -> (IconName, Hsla, String) {
    let colors = &cx.global::<AppTheme>().colors;
    match state {
        TaskState::Queued => (
            IconName::LoaderCircle,
            colors.text.muted,
            t!("tasks.state.queued").into_owned(),
        ),
        TaskState::Running => (
            IconName::LoaderCircle,
            colors.text.secondary,
            t!("tasks.state.running").into_owned(),
        ),
        TaskState::Succeeded => (
            IconName::CircleCheck,
            colors.status.success,
            t!("tasks.state.succeeded").into_owned(),
        ),
        TaskState::Failed(_) => (
            IconName::CircleAlert,
            colors.status.danger,
            t!("tasks.state.failed").into_owned(),
        ),
        TaskState::Cancelled => (
            IconName::Ban,
            colors.text.muted,
            t!("tasks.state.cancelled").into_owned(),
        ),
        TaskState::Interrupted => (
            IconName::TriangleAlert,
            colors.status.warning,
            t!("tasks.state.interrupted").into_owned(),
        ),
        TaskState::ResultUnknown(_) => (
            IconName::TriangleAlert,
            colors.status.warning,
            t!("tasks.state.result_unknown").into_owned(),
        ),
        _ => (
            IconName::Info,
            colors.text.secondary,
            t!("tasks.state.unknown").into_owned(),
        ),
    }
}

fn task_title(task: &TaskSnapshot) -> String {
    task.progress()
        .and_then(|progress| progress.stage())
        .map(localize_stage)
        .filter(|stage| !stage.is_empty())
        .unwrap_or_else(|| t!("tasks.row.unnamed").into_owned())
}

fn progress_percent(progress: &TaskProgress) -> Option<f32> {
    progress
        .fraction()
        .map(|fraction| (fraction * 100.0) as f32)
}

fn is_active(state: &TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running)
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
    use super::{FINISHED_TASK_RETENTION, finished_within_retention, is_active, needs_attention};
    use app::TaskState;
    use std::time::{Duration, Instant};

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
    }
}
