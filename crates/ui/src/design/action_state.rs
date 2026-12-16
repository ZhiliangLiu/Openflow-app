use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{Disableable, Icon, Sizable, Size, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, ElementId, Font, IntoElement,
    ParentElement as _, Pixels, RenderOnce, SharedString, Styled, Task, TextRun, Window, div, font,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::icon_button::tactile_press;
use super::icons::{Concept, concept};
use super::{project_button_metrics, scaled};
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

type ActionHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

fn ignore_dropped<T, E: std::fmt::Debug>(result: Result<T, E>) {
    if let Err(error) = result {
        logging::debug!(reason = ?error, "action state dropped before completion");
    }
}

const STATE_SLOTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ActionState {
    Idle,
    Running { progress: Option<f32> },
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionPhase {
    Idle,
    Running,
    Done,
    Failed,
}

impl ActionState {
    fn phase(self) -> ActionPhase {
        match self {
            Self::Idle => ActionPhase::Idle,
            Self::Running { .. } => ActionPhase::Running,
            Self::Done => ActionPhase::Done,
            Self::Failed => ActionPhase::Failed,
        }
    }
}

fn slot(phase: ActionPhase) -> usize {
    match phase {
        ActionPhase::Idle => 0,
        ActionPhase::Running => 1,
        ActionPhase::Done => 2,
        ActionPhase::Failed => 3,
    }
}

fn accepts_command(phase: ActionPhase) -> bool {
    match phase {
        ActionPhase::Idle | ActionPhase::Running | ActionPhase::Failed => true,
        ActionPhase::Done => false,
    }
}

fn has_leading_icon(phase: ActionPhase) -> bool {
    match phase {
        ActionPhase::Running | ActionPhase::Done => true,
        ActionPhase::Idle | ActionPhase::Failed => false,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Completion {
    last_phase: Option<ActionPhase>,
    generation: u64,
    deadline: Option<Instant>,
}

impl Completion {
    fn observe(&mut self, phase: ActionPhase, now: Instant, hold: Duration) -> bool {
        if self.last_phase == Some(phase) {
            return false;
        }
        self.last_phase = Some(phase);
        self.generation = self.generation.wrapping_add(1);
        self.deadline = match phase {
            ActionPhase::Done => Some(now + hold),
            ActionPhase::Idle | ActionPhase::Running | ActionPhase::Failed => None,
        };
        phase == ActionPhase::Done
    }

    fn visible(self, phase: ActionPhase, now: Instant) -> ActionPhase {
        match phase {
            ActionPhase::Done if self.deadline.is_some_and(|deadline| now >= deadline) => {
                ActionPhase::Idle
            }
            ActionPhase::Idle | ActionPhase::Running | ActionPhase::Done | ActionPhase::Failed => {
                phase
            }
        }
    }
}

#[derive(Default)]
struct CompletionState {
    completion: Completion,
    _task: Option<Task<()>>,
}

pub(crate) fn role_text<T: Styled>(element: T, role: TypographyRole, size: Size, cx: &App) -> T {
    let metrics = cx.global::<AppTheme>().style.typography(role, size);
    element
        .font_family(metrics.family)
        .text_size(scaled(metrics.size, cx))
        .line_height(scaled(metrics.line_height, cx))
        .font_weight(metrics.weight)
}

fn label_width(label: &SharedString, size: Size, window: &Window, cx: &App) -> Pixels {
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.typography(TypographyRole::Button, size);
    let run = TextRun {
        len: label.len(),
        font: Font {
            weight: metrics.weight,
            ..font(metrics.family)
        },
        color: theme.colors.text.primary,
        ..Default::default()
    };
    window
        .text_system()
        .shape_line(label.clone(), scaled(metrics.size, cx), &[run], None)
        .width
}

fn width_target(
    current_width: Pixels,
    icon_slot: Pixels,
    padding: Pixels,
    border: Pixels,
) -> Pixels {
    current_width + (padding + border) * 2. + icon_slot
}

fn variant_foreground(theme: &AppTheme, variant: ButtonVariant) -> gpui_kit::Hsla {
    match variant {
        ButtonVariant::Primary => theme.colors.text.on_accent,
        ButtonVariant::Danger => theme.colors.surface.canvas,
        ButtonVariant::Info | ButtonVariant::Success | ButtonVariant::Warning => {
            theme.colors.text.on_accent
        }
        ButtonVariant::Default
        | ButtonVariant::Secondary
        | ButtonVariant::Ghost
        | ButtonVariant::Link
        | ButtonVariant::Text
        | ButtonVariant::Custom(_) => theme.colors.text.primary,
    }
}

#[derive(IntoElement)]
pub struct MultiStateButton {
    id: ElementId,
    state: ActionState,
    labels: [Option<SharedString>; STATE_SLOTS],
    variant: ButtonVariant,
    handler: Option<Rc<ActionHandler>>,
    size: Option<Size>,
    disabled: bool,
}

impl MultiStateButton {
    pub fn new(id: impl Into<ElementId>, state: ActionState) -> Self {
        Self {
            id: id.into(),
            state,
            labels: std::array::from_fn(|_| None),
            variant: ButtonVariant::Default,
            handler: None,
            size: None,
            disabled: false,
        }
    }

    pub fn label(mut self, state: ActionState, label: impl Into<SharedString>) -> Self {
        self.labels[slot(state.phase())] = Some(label.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }

    fn idle_label(&self) -> SharedString {
        self.labels[slot(ActionPhase::Idle)]
            .clone()
            .unwrap_or_else(|| t!("shell.action.start").into_owned().into())
    }

    fn running_label(&self) -> SharedString {
        self.labels[slot(ActionPhase::Running)]
            .clone()
            .unwrap_or_else(|| t!("shell.action.running").into_owned().into())
    }

    fn done_label(&self) -> SharedString {
        self.labels[slot(ActionPhase::Done)]
            .clone()
            .or_else(|| self.labels[slot(ActionPhase::Idle)].clone())
            .unwrap_or_else(|| t!("shell.action.completed").into_owned().into())
    }

    fn failed_label(&self) -> SharedString {
        self.labels[slot(ActionPhase::Failed)]
            .clone()
            .or_else(|| self.labels[slot(ActionPhase::Idle)].clone())
            .unwrap_or_else(|| t!("shell.action.failed").into_owned().into())
    }
}

impl Sizable for MultiStateButton {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for MultiStateButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for MultiStateButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let completion_state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "action-state".into()),
            cx,
            |_, _| CompletionState::default(),
        );
        let theme = cx.global::<AppTheme>();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let padding = match size {
            Size::Size(_) => metrics.button_padding_x,
            _ => scaled(metrics.button_padding_x, cx),
        };
        let border = if self.variant == ButtonVariant::Default {
            theme.style.border.width
        } else {
            Pixels::ZERO
        };
        let gap = scaled(metrics.gap, cx);
        let icon_size = scaled(metrics.icon, cx);
        let running_icon_size = scaled(theme.style.size_metrics(Size::Small).icon, cx);
        let hold = theme.style.motion.confirm_hold;
        let fast = theme.style.motion.fast;
        let foreground = variant_foreground(theme, self.variant);

        let phase = self.state.phase();
        let now = cx.background_executor().now();
        let completion = completion_state.read(cx).completion;
        let new_phase = completion.last_phase != Some(phase);
        let visible = completion.visible(phase, now);
        let presentation = completion.generation + if new_phase { 1 } else { 0 };

        let idle_label = self.idle_label();
        let current_label = match visible {
            ActionPhase::Idle => idle_label.clone(),
            ActionPhase::Running => self.running_label(),
            ActionPhase::Done => self.done_label(),
            ActionPhase::Failed => self.failed_label(),
        };
        let current_width = label_width(&current_label, size, window, cx);
        let leading_icon_size = match visible {
            ActionPhase::Running => running_icon_size,
            ActionPhase::Done => icon_size,
            ActionPhase::Idle | ActionPhase::Failed => Pixels::ZERO,
        };
        let icon_slot = if has_leading_icon(visible) {
            leading_icon_size + gap
        } else {
            Pixels::ZERO
        };
        let target = width_target(current_width, icon_slot, padding, border);
        let width = motion::transition(
            ElementId::NamedChild(Arc::new(self.id.clone()), "button-width".into()),
            target,
            if window.is_window_active() {
                MotionDuration::Emphasis
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        );

        let running_progress = match self.state {
            ActionState::Running { progress } => progress,
            ActionState::Idle | ActionState::Done | ActionState::Failed => None,
        };
        let leading: Option<AnyElement> = match visible {
            ActionPhase::Running => {
                let (value, loading) = match running_progress.filter(|value| value.is_finite()) {
                    Some(value) => (value.clamp(0., 1.) * 100., false),
                    None if motion::allows_ambient(cx) && window.is_window_active() => (0., true),
                    None => (25., false),
                };
                Some(
                    ProgressCircle::new(ElementId::NamedChild(
                        Arc::new(self.id.clone()),
                        "running-progress".into(),
                    ))
                    .with_size(Size::Size(running_icon_size))
                    .value(value)
                    .loading(loading)
                    .color(foreground)
                    .into_any_element(),
                )
            }
            ActionPhase::Done => Some(
                Icon::new(concept(Concept::Copied))
                    .with_size(Size::Size(icon_size))
                    .text_color(foreground)
                    .into_any_element(),
            ),
            ActionPhase::Idle | ActionPhase::Failed => None,
        };

        let label = role_text(
            div().min_w_0().overflow_hidden(),
            TypographyRole::Button,
            size,
            cx,
        )
        .whitespace_nowrap()
        .text_ellipsis()
        .child(current_label.clone());

        let content = h_flex()
            .min_w_0()
            .items_center()
            .gap(gap)
            .when_some(leading, |row, leading| row.child(leading))
            .child(label)
            .with_animation(
                ElementId::NamedChild(
                    Arc::new(self.id.clone()),
                    format!("label-{presentation}").into(),
                ),
                Animation::new(fast),
                |content, delta| content.opacity(delta),
            );

        let can_run = !self.disabled && accepts_command(visible);
        let handler = self.handler.clone();
        let press_feedback = can_run && handler.is_some();
        let button = project_button_metrics(
            Button::new(self.id.clone()).with_variant(self.variant),
            size,
            cx,
            true,
        )
        .disabled(self.disabled)
        .accessibility_label(current_label)
        .w(width)
        .when_some(handler, |button, handler| {
            button.on_click(move |event, window, cx| {
                if can_run {
                    handler(event, window, cx);
                }
            })
        })
        .child(content);
        let (button, _) = tactile_press(
            button,
            &self.id,
            press_feedback,
            !matches!(
                self.variant,
                ButtonVariant::Ghost | ButtonVariant::Link | ButtonVariant::Text
            ),
            false,
            window,
            cx,
        );

        let state = completion_state.clone();
        div()
            .flex_shrink_0()
            .on_children_prepainted(move |_, window, cx| {
                if !new_phase {
                    return;
                }
                let deferred = state.clone();
                window.defer(cx, move |window, cx| {
                    let start = cx.background_executor().now();
                    deferred.update(cx, |state, cx| {
                        if state.completion.last_phase == Some(phase) {
                            return;
                        }
                        state._task = None;
                        if !state.completion.observe(phase, start, hold) {
                            return;
                        }
                        if state.completion.last_phase != Some(ActionPhase::Done) {
                            return;
                        }
                        let Some(deadline) = state.completion.deadline else {
                            return;
                        };
                        let generation = state.completion.generation;
                        let delay =
                            deadline.saturating_duration_since(cx.background_executor().now());
                        state._task = Some(cx.spawn_in(window, async move |weak, cx| {
                            cx.background_executor().timer(delay).await;
                            ignore_dropped(weak.update_in(cx, |state, _window, cx| {
                                if state.completion.generation == generation {
                                    cx.notify();
                                }
                            }));
                        }));
                    });
                });
            })
            .child(button)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::px;

    use super::{ActionPhase, Completion, width_target};

    #[test]
    fn done_deadline_does_not_restart_on_same_input() {
        let start = Instant::now();
        let hold = Duration::from_millis(500);
        let mut completion = Completion::default();

        assert!(completion.observe(ActionPhase::Done, start, hold));
        let deadline = completion.deadline;
        assert_eq!(deadline, Some(start + hold));

        assert!(!completion.observe(ActionPhase::Done, start + hold / 2, hold));
        assert_eq!(completion.deadline, deadline);
        assert_eq!(
            completion.visible(ActionPhase::Done, start + hold - Duration::from_millis(1)),
            ActionPhase::Done
        );
        assert_eq!(
            completion.visible(ActionPhase::Done, start + hold),
            ActionPhase::Idle
        );

        assert!(!completion.observe(ActionPhase::Idle, start + hold, hold));
        assert_eq!(completion.deadline, None);
        assert_eq!(
            completion.visible(ActionPhase::Idle, start + hold),
            ActionPhase::Idle
        );
        assert!(completion.observe(ActionPhase::Done, start + hold, hold));
        assert_eq!(completion.deadline, Some(start + hold * 2));
    }

    #[test]
    fn running_click_cancels_and_failed_click_retries() {
        assert!(super::accepts_command(ActionPhase::Running));
        assert!(super::accepts_command(ActionPhase::Failed));
        assert!(!super::accepts_command(ActionPhase::Done));

        let start = Instant::now();
        let hold = Duration::from_millis(500);
        let mut completion = Completion::default();
        assert!(!completion.observe(ActionPhase::Running, start, hold));
        assert!(!completion.observe(ActionPhase::Failed, start, hold));
        assert_eq!(completion.deadline, None);
        assert!(completion.observe(ActionPhase::Done, start, hold));
        assert!(!completion.observe(ActionPhase::Idle, start + hold, hold));
        assert_eq!(
            completion.visible(ActionPhase::Idle, start + hold),
            ActionPhase::Idle
        );
        assert!(!completion.observe(ActionPhase::Running, start + hold, hold));
    }

    #[test]
    fn width_target_fits_the_visible_label_in_every_phase() {
        let idle = px(80.);
        let failure = px(160.);
        let padding = px(10.);
        let border = px(1.);

        let idle_width = width_target(idle, px(0.), padding, border);
        let failed_width = width_target(failure, px(0.), padding, border);

        assert_eq!(idle_width, idle + (padding + border) * 2.);
        assert_eq!(failed_width, failure + (padding + border) * 2.);
        assert_eq!(
            width_target(idle, px(20.), padding, border),
            idle + (padding + border) * 2. + px(20.)
        );
        assert!(failed_width > idle_width);
    }
}
