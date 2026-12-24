use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::{Disableable, Icon, Sizable, Size, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, App, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    div, relative,
};
use theme::{AppTheme, FocusRingPlacement, Interaction, TypographyRole};

use super::action_state::role_text;
use super::icons::{Concept, concept};
use super::scaled;
use crate::motion::{self, MotionSpring};

type HoldCallback = Rc<dyn Fn(&mut Window, &mut App)>;

fn ignore_dropped<T, E: std::fmt::Debug>(result: Result<T, E>) {
    if let Err(error) = result {
        logging::debug!(reason = ?error, "hold button state dropped");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoldSource {
    LeftMouse,
    Space,
    Enter,
}

impl HoldSource {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "space" => Some(Self::Space),
            "enter" => Some(Self::Enter),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum HoldProgress {
    #[default]
    Idle,
    Holding {
        source: HoldSource,
        started: Instant,
        deadline: Instant,
        generation: u64,
    },
    Confirmed {
        generation: u64,
        reset_at: Instant,
        released: bool,
    },
}

impl HoldProgress {
    fn begin(&mut self, source: HoldSource, now: Instant, hold: Duration, generation: u64) -> bool {
        if !matches!(self, Self::Idle) {
            return false;
        }
        *self = Self::Holding {
            source,
            started: now,
            deadline: now + hold,
            generation,
        };
        true
    }

    fn confirm(&mut self, generation: u64, now: Instant, dwell: Duration) -> bool {
        match *self {
            Self::Holding {
                generation: held,
                deadline,
                ..
            } if held == generation && now >= deadline => {
                *self = Self::Confirmed {
                    generation,
                    reset_at: now + dwell,
                    released: false,
                };
                true
            }
            Self::Idle | Self::Holding { .. } | Self::Confirmed { .. } => false,
        }
    }

    fn reset(&mut self, now: Instant) -> bool {
        match *self {
            Self::Confirmed {
                reset_at, released, ..
            } if released && now >= reset_at => {
                *self = Self::Idle;
                true
            }
            Self::Idle | Self::Holding { .. } | Self::Confirmed { .. } => false,
        }
    }

    fn holding_source(self) -> Option<HoldSource> {
        match self {
            Self::Holding { source, .. } => Some(source),
            Self::Idle | Self::Confirmed { .. } => None,
        }
    }

    fn is_holding(self) -> bool {
        matches!(self, Self::Holding { .. })
    }

    fn is_confirmed(self) -> bool {
        matches!(self, Self::Confirmed { .. })
    }
}

fn wake_times(started: Instant, hold: Duration, reduced_motion: bool) -> Vec<Instant> {
    let mut wakes = Vec::new();
    if reduced_motion {
        for fraction in [0.25, 0.5, 0.75] {
            wakes.push(started + hold.mul_f32(fraction));
        }
    }
    wakes.push(started + hold);
    wakes
}

#[derive(Clone, Copy)]
struct Rollback {
    generation: u64,
    target: f32,
}

struct HoldState {
    progress: HoldProgress,
    next_generation: u64,
    _hold_task: Option<Task<()>>,
    _reset_task: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    confirm: Option<HoldCallback>,
    cancel: Option<HoldCallback>,
    enabled: bool,
    fill: Rc<Cell<f32>>,
    rollback: Option<Rollback>,
}

impl HoldState {
    fn new(focus: FocusHandle, subscriptions: Vec<Subscription>) -> Self {
        Self {
            progress: HoldProgress::Idle,
            next_generation: 1,
            _hold_task: None,
            _reset_task: None,
            focus,
            _subscriptions: subscriptions,
            confirm: None,
            cancel: None,
            enabled: true,
            fill: Rc::new(Cell::new(0.)),
            rollback: None,
        }
    }
}

fn begin_hold(
    state: &mut HoldState,
    source: HoldSource,
    window: &mut Window,
    cx: &mut Context<HoldState>,
) {
    state.focus.focus(window, cx);
    if !state.enabled || !state.focus.is_rendered(window) {
        return;
    }
    if state.progress.holding_source().is_some() {
        return;
    }
    let now = cx.background_executor().now();
    let hold = cx.global::<AppTheme>().style.motion.hold;
    let generation = state.next_generation;
    if !state.progress.begin(source, now, hold, generation) {
        return;
    }
    state.next_generation = state.next_generation.wrapping_add(1);
    state.rollback = None;
    state._reset_task = None;
    state.fill.set(0.);
    let reduced_motion = cx.reduce_motion();
    let wakes = wake_times(now, hold, reduced_motion);
    let count = wakes.len();
    state._hold_task = Some(cx.spawn_in(window, async move |weak, cx| {
        for (index, wake) in wakes.into_iter().enumerate() {
            loop {
                let remaining = wake.saturating_duration_since(cx.background_executor().now());
                if remaining.is_zero() {
                    break;
                }
                cx.background_executor().timer(remaining).await;
            }
            if index + 1 == count {
                if weak
                    .update_in(cx, |state, window, cx| {
                        confirm_hold(state, generation, window, cx)
                    })
                    .is_err()
                {
                    return;
                }
            } else if weak
                .update_in(cx, |state, _window, cx| {
                    if state.progress.is_holding() {
                        cx.notify();
                    }
                })
                .is_err()
            {
                return;
            }
        }
    }));
    cx.notify();
}

fn confirm_hold(
    state: &mut HoldState,
    generation: u64,
    window: &mut Window,
    cx: &mut Context<HoldState>,
) {
    let now = cx.background_executor().now();
    let deadline = match state.progress {
        HoldProgress::Holding {
            generation: held,
            deadline,
            ..
        } if held == generation => deadline,
        HoldProgress::Idle | HoldProgress::Holding { .. } | HoldProgress::Confirmed { .. } => {
            return;
        }
    };
    if now < deadline {
        return;
    }
    if !state.enabled
        || !window.is_window_active()
        || !state.focus.is_focused(window)
        || !state.focus.is_rendered(window)
    {
        cancel_hold(state, window, cx);
        return;
    }
    let dwell = cx.global::<AppTheme>().style.motion.confirm_hold;
    if !state.progress.confirm(generation, now, dwell) {
        return;
    }
    state.fill.set(1.);
    if let Some(confirm) = state.confirm.clone() {
        window.defer(cx, move |window, cx| confirm(window, cx));
    }
    let reset_at = now + dwell;
    state._reset_task = Some(cx.spawn_in(window, async move |weak, cx| {
        loop {
            let remaining = reset_at.saturating_duration_since(cx.background_executor().now());
            if remaining.is_zero() {
                break;
            }
            cx.background_executor().timer(remaining).await;
        }
        ignore_dropped(weak.update_in(cx, |state, _window, cx| {
            let matches = matches!(
                state.progress,
                HoldProgress::Confirmed {
                    generation: held,
                    ..
                } if held == generation
            );
            if matches && state.progress.reset(cx.background_executor().now()) {
                cx.notify();
            }
        }));
    }));
    cx.notify();
}

fn cancel_hold(state: &mut HoldState, window: &mut Window, cx: &mut Context<HoldState>) {
    let generation = match state.progress {
        HoldProgress::Holding { generation, .. } => generation,
        HoldProgress::Idle | HoldProgress::Confirmed { .. } => return,
    };
    state.progress = HoldProgress::Idle;
    let freshly_painted = state.fill.get();
    if cx.reduce_motion() || !window.is_window_active() {
        state.rollback = None;
        state.fill.set(0.);
    } else {
        state.rollback = Some(Rollback {
            generation,
            target: freshly_painted,
        });
        let weak = cx.weak_entity();
        window.on_next_frame(move |_window, cx| {
            ignore_dropped(weak.update(cx, |state, cx| {
                if state
                    .rollback
                    .is_some_and(|rollback| rollback.generation == generation)
                {
                    state.rollback = Some(Rollback {
                        generation,
                        target: 0.,
                    });
                    cx.notify();
                }
            }));
        });
    }
    if let Some(cancel) = state.cancel.clone() {
        window.defer(cx, move |window, cx| cancel(window, cx));
    }
    cx.notify();
}

fn unlatch_confirmed(state: &mut HoldState, cx: &mut Context<HoldState>) {
    if let HoldProgress::Confirmed { released, .. } = &mut state.progress {
        *released = true;
    }
    let now = cx.background_executor().now();
    let reset_to_idle = state.progress.reset(now);
    if reset_to_idle {
        state._reset_task = None;
        cx.notify();
    } else if state.progress.is_confirmed() {
        cx.notify();
    }
}

fn release_source(
    state: &mut HoldState,
    source: HoldSource,
    window: &mut Window,
    cx: &mut Context<HoldState>,
) {
    match state.progress {
        HoldProgress::Holding { source: held, .. } if held == source => {
            cancel_hold(state, window, cx);
            state._hold_task = None;
        }
        HoldProgress::Confirmed { .. } => unlatch_confirmed(state, cx),
        HoldProgress::Idle | HoldProgress::Holding { .. } => {}
    }
}

fn interrupt_hold(state: &mut HoldState, window: &mut Window, cx: &mut Context<HoldState>) -> bool {
    if state.progress.is_holding() {
        cancel_hold(state, window, cx);
        state._hold_task = None;
        return true;
    }
    if state.progress.is_confirmed() {
        unlatch_confirmed(state, cx);
    }
    false
}

fn fill_for(
    progress: HoldProgress,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Option<(u64, Duration)>) {
    match progress {
        HoldProgress::Confirmed { .. } => (1., None),
        HoldProgress::Holding {
            started,
            deadline,
            generation,
            ..
        } => {
            let reduced = cx.reduce_motion();
            let active = window.is_window_active() && focus.is_focused(window);
            if reduced || !active {
                let elapsed = cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(started)
                    .as_secs_f32();
                let total = deadline
                    .saturating_duration_since(started)
                    .as_secs_f32()
                    .max(f32::EPSILON);
                let fraction = (elapsed / total).clamp(0., 0.75);
                ((fraction * 4.).floor() / 4., None)
            } else {
                (0., Some((generation, deadline - started)))
            }
        }
        HoldProgress::Idle => (0., None),
    }
}

#[derive(IntoElement)]
pub struct HoldToConfirmButton {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    on_confirm: Option<HoldCallback>,
    on_cancel: Option<HoldCallback>,
    size: Option<Size>,
    disabled: bool,
}

impl HoldToConfirmButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            on_confirm: None,
            on_cancel: None,
            size: None,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }
}

impl Sizable for HoldToConfirmButton {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for HoldToConfirmButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for HoldToConfirmButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "hold-state".into()),
            cx,
            |window, cx| {
                let focus = cx.focus_handle();
                let blur = cx.on_blur(&focus, window, |state, window, cx| {
                    interrupt_hold(state, window, cx);
                });
                let activation = cx.observe_window_activation(window, |state, window, cx| {
                    if !window.is_window_active() {
                        interrupt_hold(state, window, cx);
                    }
                });
                HoldState::new(focus, vec![blur, activation])
            },
        );
        let theme = cx.global::<AppTheme>();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let radius = match size {
            Size::XSmall | Size::Small => theme.style.radius.sm,
            Size::Medium | Size::Large | Size::Size(_) => theme.style.radius.md,
        };
        let base = theme.colors.surface.raised;
        let hover = theme.state_layer(base, Interaction::Hover);
        let pressed = theme.state_layer(base, Interaction::Pressed);
        let danger = theme.colors.status.danger;
        let danger_surface = theme.danger_surface();
        let disabled_text = theme.colors.text.muted;
        let disabled_border = theme.colors.border.subtle;
        let focus_shadow = theme.focus_ring(FocusRingPlacement::Outset, base);
        let gap = scaled(metrics.gap, cx);
        let icon_size = scaled(metrics.icon, cx);
        let height = scaled(metrics.button_height, cx);
        let padding = scaled(metrics.button_padding_x, cx);
        let radius = scaled(radius, cx);
        let border = theme.style.border.width;
        let label = self.label.clone();
        let enabled = !self.disabled;

        let progress = state.read(cx).progress;
        let fill = state.read(cx).fill.clone();
        let rollback = state.read(cx).rollback;
        let focus = state.read(cx).focus.clone();
        let (fraction, animation) = fill_for(progress, &focus, window, cx);
        fill.set(fraction);
        let confirmed = progress.is_confirmed();

        let fill_layer = div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .bg(danger_surface);
        let fill_layer = match animation {
            Some((generation, duration)) => {
                let painted = fill.clone();
                fill_layer
                    .with_animation(
                        ElementId::NamedChild(
                            Arc::new(self.id.clone()),
                            format!("fill-{generation}").into(),
                        ),
                        Animation::new(duration),
                        move |layer, delta| {
                            painted.set(delta);
                            layer.w(relative(delta))
                        },
                    )
                    .into_any_element()
            }
            None => {
                let sample = match rollback {
                    Some(rollback) => motion::spring(
                        ElementId::NamedChild(
                            Arc::new(self.id.clone()),
                            format!("rollback-{}", rollback.generation).into(),
                        ),
                        rollback.target,
                        MotionSpring::Control,
                        window,
                        cx,
                    )
                    .clamp(0., 1.),
                    None => fraction,
                };
                fill.set(sample);
                fill_layer.w(relative(sample)).into_any_element()
            }
        };

        let check = Icon::new(concept(Concept::Copied))
            .with_size(Size::Size(icon_size))
            .text_color(danger);
        let leading = self.icon.clone().map(|icon| {
            icon.with_size(Size::Size(icon_size))
                .text_color(if enabled { danger } else { disabled_text })
        });
        let label_text = role_text(div(), TypographyRole::Button, size, cx).child(label.clone());
        let entity = state.downgrade();
        let live_confirm = self.on_confirm.clone();
        let live_cancel = self.on_cancel.clone();
        let content = h_flex()
            .relative()
            .items_center()
            .justify_center()
            .gap(gap)
            .when(confirmed, |row| row.child(check))
            .when(!confirmed, |row| {
                row.when_some(leading, |row, icon| row.child(icon))
                    .child(label_text)
            })
            .on_children_prepainted(move |_, window, cx| {
                let entity = entity.clone();
                let live_confirm = live_confirm.clone();
                let live_cancel = live_cancel.clone();
                window.defer(cx, move |window, cx| {
                    ignore_dropped(entity.update(cx, |state, cx| {
                        state.enabled = enabled;
                        state.confirm = live_confirm;
                        state.cancel = live_cancel;
                        if !enabled {
                            if state.progress.is_holding() {
                                cancel_hold(state, window, cx);
                                state._hold_task = None;
                            } else if let HoldProgress::Confirmed { released, .. } =
                                &mut state.progress
                            {
                                *released = true;
                                if state.progress.reset(cx.background_executor().now()) {
                                    cx.notify();
                                }
                            }
                        }
                    }));
                });
            });

        div()
            .id(self.id.clone())
            .test_support()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(height)
            .px(padding)
            .rounded(radius)
            .border(border)
            .border_color(if enabled { danger } else { disabled_border })
            .bg(base)
            .text_color(if enabled { danger } else { disabled_text })
            .overflow_hidden()
            .track_focus(&focus)
            .tab_stop(enabled)
            .role(Role::Button)
            .aria_label(label)
            .when(enabled, |control| {
                control
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .focus_visible(move |style| style.shadow(focus_shadow))
            })
            .child(fill_layer)
            .child(content)
            .when(enabled, |control| {
                let down = state.downgrade();
                let up = state.downgrade();
                let up_out = state.downgrade();
                let exit = state.downgrade();
                let key_down = state.downgrade();
                let key_up = state.downgrade();
                control
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.prevent_default();
                        ignore_dropped(down.update(cx, |state, cx| {
                            begin_hold(state, HoldSource::LeftMouse, window, cx);
                        }));
                    })
                    .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                        ignore_dropped(up.update(cx, |state, cx| {
                            release_source(state, HoldSource::LeftMouse, window, cx);
                        }));
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                        ignore_dropped(up_out.update(cx, |state, cx| {
                            release_source(state, HoldSource::LeftMouse, window, cx);
                        }));
                    })
                    .on_mouse_exit(move |_, window, cx| {
                        ignore_dropped(exit.update(cx, |state, cx| {
                            release_source(state, HoldSource::LeftMouse, window, cx);
                        }));
                    })
                    .on_key_down(move |event, window, cx| {
                        if event.is_held || event.keystroke.modifiers.modified() {
                            return;
                        }
                        let key = event.keystroke.key.as_str();
                        if key == "escape" {
                            let held = state_is_holding(&key_down, cx);
                            ignore_dropped(key_down.update(cx, |state, cx| {
                                interrupt_hold(state, window, cx);
                            }));
                            if held {
                                cx.stop_propagation();
                            }
                        } else if let Some(source) = HoldSource::from_key(key) {
                            ignore_dropped(key_down.update(cx, |state, cx| {
                                begin_hold(state, source, window, cx);
                            }));
                            cx.stop_propagation();
                        }
                    })
                    .on_key_up(move |event, window, cx| {
                        if let Some(source) = HoldSource::from_key(event.keystroke.key.as_str()) {
                            ignore_dropped(key_up.update(cx, |state, cx| {
                                release_source(state, source, window, cx);
                            }));
                        }
                    })
            })
    }
}

fn state_is_holding(state: &gpui_kit::WeakEntity<HoldState>, cx: &App) -> bool {
    state
        .read_with(cx, |state, _| state.progress.is_holding())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        Context, IntoElement, MouseButton, ParentElement as _, Render, Styled as _, TestAppContext,
        Window, div,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{HoldProgress, HoldSource, HoldToConfirmButton, wake_times};

    #[test]
    fn hold_confirms_once_at_deadline() {
        let start = Instant::now();
        let hold = Duration::from_millis(420);
        let dwell = Duration::from_millis(300);
        let mut progress = HoldProgress::Idle;

        assert!(progress.begin(HoldSource::LeftMouse, start, hold, 7));
        assert!(!progress.confirm(7, start + hold - Duration::from_millis(1), dwell));
        assert!(progress.confirm(7, start + hold, dwell));
        assert!(!progress.confirm(7, start + hold, dwell));
        assert!(progress.is_confirmed());
    }

    #[test]
    fn abort_paths_invalidate_pending_deadline() {
        let start = Instant::now();
        let hold = Duration::from_millis(420);
        let dwell = Duration::from_millis(300);

        let mut released = HoldProgress::Idle;
        assert!(released.begin(HoldSource::LeftMouse, start, hold, 1));
        released = HoldProgress::Idle;
        assert!(!released.confirm(1, start + hold, dwell));

        let mut blurred = HoldProgress::Idle;
        assert!(blurred.begin(HoldSource::Space, start, hold, 2));
        blurred = HoldProgress::Idle;
        assert!(!blurred.confirm(2, start + hold, dwell));

        let mut current = HoldProgress::Idle;
        assert!(current.begin(HoldSource::LeftMouse, start, hold, 3));
        assert!(current.confirm(3, start + hold, dwell));
        current = HoldProgress::Idle;
        assert!(!current.confirm(3, start + hold, dwell));
    }

    #[test]
    fn key_repeat_and_second_source_cannot_rearm() {
        let start = Instant::now();
        let hold = Duration::from_millis(420);
        let mut progress = HoldProgress::Idle;

        assert!(progress.begin(HoldSource::Space, start, hold, 1));
        assert!(!progress.begin(HoldSource::Enter, start, hold, 2));
        assert_eq!(progress.holding_source(), Some(HoldSource::Space));
        assert!(!progress.begin(HoldSource::Space, start, hold, 3));
    }

    struct HoldFixture {
        confirms: Rc<Cell<usize>>,
        cancels: Rc<Cell<usize>>,
    }

    impl Render for HoldFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let confirms = self.confirms.clone();
            let cancels = self.cancels.clone();
            div().size_full().child(
                HoldToConfirmButton::new("hold-delete", "Hold to delete 3 nodes")
                    .on_confirm(move |_, _| confirms.set(confirms.get() + 1))
                    .on_cancel(move |_, _| cancels.set(cancels.get() + 1)),
            )
        }
    }

    #[gpui_kit::test]
    fn pointer_hold_confirms_once_and_early_release_cancels(cx: &mut TestAppContext) {
        let (hold, dwell) = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            let motion = cx.global::<AppTheme>().style.motion;
            (motion.hold, motion.confirm_hold)
        });
        let confirms = Rc::new(Cell::new(0));
        let cancels = Rc::new(Cell::new(0));
        let app = cx.clone();
        let (_, window) = cx.add_window_view(|_, _| HoldFixture {
            confirms: confirms.clone(),
            cancels: cancels.clone(),
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        let center = window.update(|window, _| window.find("hold-delete").bounds().center());

        window.update(|window, cx| window.pointer_down(center, MouseButton::Left, cx));
        app.run_until_parked();
        app.background_executor
            .advance_clock(hold.saturating_sub(Duration::from_millis(60)));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(confirms.get(), 0, "a press below the hold must not confirm");
        assert_eq!(cancels.get(), 0);

        app.background_executor
            .advance_clock(Duration::from_millis(120));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(confirms.get(), 1, "holding to the deadline confirms once");
        assert_eq!(cancels.get(), 0);

        window.update(|window, cx| window.pointer_up(center, MouseButton::Left, cx));
        app.background_executor
            .advance_clock(dwell + Duration::from_millis(100));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));

        window.update(|window, cx| window.pointer_down(center, MouseButton::Left, cx));
        app.background_executor
            .advance_clock(Duration::from_millis(200));
        app.run_until_parked();
        window.update(|window, cx| window.pointer_up(center, MouseButton::Left, cx));
        app.background_executor
            .advance_clock(hold + dwell + Duration::from_millis(100));
        app.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        assert_eq!(confirms.get(), 1, "an early release never confirms");
        assert_eq!(cancels.get(), 1, "an early release cancels once");
    }

    #[test]
    fn reduced_motion_preserves_deadline() {
        let start = Instant::now();
        let hold = Duration::from_millis(420);
        let standard = wake_times(start, hold, false);
        let reduced = wake_times(start, hold, true);

        assert_eq!(standard, vec![start + hold]);
        assert_eq!(reduced.last(), Some(&(start + hold)));
        assert_eq!(reduced.len(), 4);
        assert!(reduced[..3].iter().all(|wake| *wake < start + hold));
    }
}
