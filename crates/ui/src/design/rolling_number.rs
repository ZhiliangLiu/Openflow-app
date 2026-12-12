use std::marker::PhantomData;
use std::time::{Duration, Instant};

use gpui_kit::base::motion::Easing;
use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::{scaled, typography};
use crate::motion::{self, MotionEasing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RollingMode {
    #[default]
    Odometer,
    PopIn,
}

#[derive(IntoElement)]
pub struct RollingNumber {
    id: ElementId,
    text: SharedString,
    value: Option<f64>,
    mode: RollingMode,
    size: Option<Size>,
    color: Option<Hsla>,
    reserve: Option<SharedString>,
    accessible_label: Option<SharedString>,
}

impl RollingNumber {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            value: None,
            mode: RollingMode::default(),
            size: None,
            color: None,
            reserve: None,
            accessible_label: None,
        }
    }

    pub fn value(mut self, value: f64) -> Self {
        self.value = value.is_finite().then_some(value);
        self
    }

    pub fn mode(mut self, mode: RollingMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = Some(size);
        self
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn reserve(mut self, text: impl Into<SharedString>) -> Self {
        self.reserve = Some(text.into());
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

impl RenderOnce for RollingNumber {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        animated_label(
            self.id.clone(),
            move |state: &mut RollingState, window, cx| self.layout(state, window, cx),
        )
    }
}

#[derive(Default)]
struct RollingState {
    text: Option<SharedString>,
    value: Option<f64>,
    direction: f32,
    slots: Vec<Swap<char>>,
}

impl RollingNumber {
    fn layout(&self, state: &mut RollingState, window: &Window, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.typography(TypographyRole::Metadata, size);
        let height = scaled(metrics.line_height, cx);
        let distance = scaled(theme.style.motion.distance_short, cx) * 0.5;
        let mut frame = SwapFrame::new(self.mode == RollingMode::Odometer, window, cx);

        let value = self.value.or_else(|| {
            self.text
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
        });
        if state.text.as_ref() != Some(&self.text) {
            state.direction = if matches!(
                value.zip(state.value),
                Some((next, previous)) if next < previous
            ) {
                -1.
            } else {
                1.
            };
        }
        state.value = value;
        let previous_text = state.text.as_deref().unwrap_or_default();
        let mut columns = Vec::new();
        let slot_count = state
            .slots
            .len()
            .max(previous_text.chars().count())
            .max(self.text.chars().count());
        let slots = digit_slots(previous_text, &self.text)
            .chain(std::iter::repeat((None, None)))
            .take(slot_count);
        for (index, (previous, next)) in slots.enumerate() {
            if state.slots.len() == index {
                let mut slot = Swap::default();
                if state.text.is_some() {
                    slot.finish(previous.filter(char::is_ascii_digit));
                }
                state.slots.push(slot);
            }
            let slot = &mut state.slots[index];
            let mut column = div().relative().h(height).overflow_hidden();
            if let Some(value) = next.filter(|value| !value.is_ascii_digit()) {
                slot.finish(None);
                columns.push((index, column.child(SharedString::from(value))));
                continue;
            }
            let (enter, exit) = match self.mode {
                RollingMode::Odometer => {
                    let enter = height * state.direction;
                    (enter, -enter)
                }
                RollingMode::PopIn => (distance, -distance),
            };
            column = column.child(div().invisible().child("0"));
            slot.retarget(next, enter, exit, &frame);
            for (value, pose) in slot.sample(&mut frame) {
                column = column.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(pose.offset)
                        .opacity(pose.opacity)
                        .child(SharedString::from(value)),
                );
            }
            if next.is_some() || !slot.layers.is_empty() {
                columns.push((index, column));
            }
        }
        state.text = Some(self.text.clone());
        let slot_count = columns.last().map_or(0, |(index, _)| index + 1);
        state.slots.truncate(slot_count);
        frame.request_next(window);
        typography(
            div()
                .id("number")
                .role(Role::Label)
                .aria_label(
                    self.accessible_label
                        .clone()
                        .unwrap_or_else(|| self.text.clone()),
                )
                .flex()
                .flex_col()
                .flex_shrink_0()
                .h(height)
                .whitespace_nowrap(),
            TypographyRole::Metadata,
            size,
            cx,
        )
        .when_some(self.color, |label, color| label.text_color(color))
        .when_some(self.reserve.clone(), |label, reserve| {
            label.child(
                div().flex().h_0().invisible().children(
                    reserve
                        .chars()
                        .map(|value| div().child(SharedString::from(value))),
                ),
            )
        })
        .child(
            div()
                .flex()
                .justify_end()
                .children(columns.into_iter().rev().map(|(_, column)| column)),
        )
        .into_any_element()
    }
}

fn digit_slots(previous: &str, next: &str) -> impl Iterator<Item = (Option<char>, Option<char>)> {
    let mut previous = previous.chars().rev();
    let mut next = next.chars().rev();
    std::iter::from_fn(move || {
        let pair = (previous.next(), next.next());
        (pair.0.is_some() || pair.1.is_some()).then_some(pair)
    })
}

pub(super) fn animated_label<S: Default + 'static>(
    id: ElementId,
    layout: impl Fn(&mut S, &Window, &App) -> AnyElement + 'static,
) -> impl IntoElement {
    AnimatedLabel {
        id,
        layout,
        state: PhantomData::<S>,
    }
}

struct AnimatedLabel<S, F> {
    id: ElementId,
    layout: F,
    state: PhantomData<S>,
}

impl<S, F> Element for AnimatedLabel<S, F>
where
    S: Default + 'static,
    F: Fn(&mut S, &Window, &App) -> AnyElement + 'static,
{
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut label = if let Some(id) = id {
            window.with_element_state(id, |state: Option<S>, window| {
                let mut state = state.unwrap_or_default();
                let label = (self.layout)(&mut state, window, cx);
                (label, state)
            })
        } else {
            (self.layout)(&mut S::default(), window, cx)
        };
        (label.request_layout(window, cx), label)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        label: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        label.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        label: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        label.paint(window, cx);
    }
}

pub(super) struct SwapFrame {
    now: Instant,
    active: bool,
    spatial: Duration,
    opacity: Duration,
    enter: Easing,
    exit: Easing,
    animating: bool,
}

impl SwapFrame {
    pub(super) fn new(normal: bool, window: &Window, cx: &App) -> Self {
        let tokens = cx.global::<AppTheme>().style.motion;
        let duration = if normal { tokens.normal } else { tokens.fast };
        let reduced = cx.reduce_motion();
        Self {
            now: cx.background_executor().now(),
            active: window.is_window_active(),
            spatial: if reduced { tokens.instant } else { duration },
            opacity: if reduced {
                duration.min(tokens.fast)
            } else {
                duration
            },
            enter: motion::easing(
                if normal {
                    MotionEasing::Move
                } else {
                    MotionEasing::Enter
                },
                cx,
            ),
            exit: motion::easing(
                if normal {
                    MotionEasing::Move
                } else {
                    MotionEasing::Exit
                },
                cx,
            ),
            animating: false,
        }
    }

    pub(super) fn request_next(self, window: &Window) {
        if self.animating && self.active {
            let view = window.current_view();
            window.on_next_frame(move |window, cx| {
                if window.is_window_active() {
                    cx.notify(view);
                }
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub(super) offset: Pixels,
    pub(super) opacity: f32,
}

impl Pose {
    const VISIBLE: Self = Self {
        offset: Pixels::ZERO,
        opacity: 1.,
    };
}

struct Layer<T> {
    value: T,
    started: Instant,
    from: Pose,
    to: Pose,
}

impl<T> Layer<T> {
    fn finished(&self, frame: &SwapFrame) -> bool {
        frame.now.saturating_duration_since(self.started) >= frame.spatial.max(frame.opacity)
            || self.from == self.to
            || (self.from.opacity == 0. && self.to.opacity == 0.)
    }

    fn pose(&self, frame: &SwapFrame) -> Pose {
        let elapsed = frame.now.saturating_duration_since(self.started);
        let easing = if self.to.opacity == 0. {
            &frame.exit
        } else {
            &frame.enter
        };
        let progress = |duration: Duration| {
            if duration <= elapsed {
                1.
            } else {
                easing.sample(elapsed.as_secs_f32() / duration.as_secs_f32())
            }
        };
        Pose {
            offset: if frame.spatial.is_zero() {
                Pixels::ZERO
            } else {
                self.from.offset + (self.to.offset - self.from.offset) * progress(frame.spatial)
            },
            opacity: self.from.opacity
                + (self.to.opacity - self.from.opacity) * progress(frame.opacity),
        }
    }
}

pub(super) struct Swap<T> {
    initialized: bool,
    target: Option<T>,
    layers: Vec<Layer<T>>,
}

impl<T> Default for Swap<T> {
    fn default() -> Self {
        Self {
            initialized: false,
            target: None,
            layers: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> Swap<T> {
    fn finish(&mut self, target: Option<T>) {
        self.initialized = true;
        self.target = target;
        self.layers.clear();
    }

    pub(super) fn retarget(
        &mut self,
        target: Option<T>,
        enter: Pixels,
        exit: Pixels,
        frame: &SwapFrame,
    ) {
        if !self.initialized || !frame.active {
            self.finish(target);
            return;
        }
        if self.target == target {
            return;
        }
        let (enter, exit) = if frame.spatial.is_zero() {
            (Pixels::ZERO, Pixels::ZERO)
        } else {
            (enter, exit)
        };
        self.layers.retain(|layer| !layer.finished(frame));
        for layer in &mut self.layers {
            let to = if target.as_ref() == Some(&layer.value) {
                Pose::VISIBLE
            } else if self.target.as_ref() == Some(&layer.value) {
                Pose {
                    offset: exit,
                    opacity: 0.,
                }
            } else {
                continue;
            };
            layer.from = layer.pose(frame);
            layer.to = to;
            layer.started = frame.now;
        }
        if let Some(value) = &self.target
            && !self.layers.iter().any(|layer| &layer.value == value)
        {
            self.layers.push(Layer {
                value: value.clone(),
                started: frame.now,
                from: Pose::VISIBLE,
                to: Pose {
                    offset: exit,
                    opacity: 0.,
                },
            });
        }
        if let Some(value) = &target
            && !self.layers.iter().any(|layer| &layer.value == value)
        {
            self.layers.push(Layer {
                value: value.clone(),
                started: frame.now,
                from: Pose {
                    offset: enter,
                    opacity: 0.,
                },
                to: Pose::VISIBLE,
            });
        }
        self.target = target;
    }

    pub(super) fn sample(&mut self, frame: &mut SwapFrame) -> Vec<(T, Pose)> {
        self.layers.retain(|layer| !layer.finished(frame));
        frame.animating |= !self.layers.is_empty();
        let mut samples = self
            .layers
            .iter()
            .map(|layer| (layer.value.clone(), layer.pose(frame)))
            .collect::<Vec<_>>();
        if let Some(target) = &self.target
            && !samples.iter().any(|(value, _)| value == target)
        {
            samples.push((target.clone(), Pose::VISIBLE));
        }
        samples
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::base::h_flex;
    use gpui_kit::base::motion::Easing;
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, TestAppContext,
        Window, div, px,
    };
    use theme::{MotionTokens, ThemePreference, ThemeRegistry};

    use super::{Pose, RollingNumber, Swap, SwapFrame, digit_slots};
    use crate::design::TextStateSwap;

    #[test]
    fn digit_slots_align_from_the_right_when_length_changes() {
        assert_eq!(
            digit_slots("99%", "100%").collect::<Vec<_>>(),
            vec![
                (Some('%'), Some('%')),
                (Some('9'), Some('0')),
                (Some('9'), Some('0')),
                (None, Some('1')),
            ],
        );
        assert_eq!(
            digit_slots("1,000", "999").collect::<Vec<_>>(),
            vec![
                (Some('0'), Some('9')),
                (Some('0'), Some('9')),
                (Some('0'), Some('9')),
                (Some(','), None),
                (Some('1'), None),
            ],
        );
    }

    fn sample_frame(now: Instant, active: bool, reduced: bool) -> SwapFrame {
        let motion = MotionTokens::default();
        SwapFrame {
            now,
            active,
            spatial: if reduced {
                Duration::ZERO
            } else {
                motion.normal
            },
            opacity: if reduced { motion.fast } else { motion.normal },
            enter: Easing::Linear,
            exit: Easing::Linear,
            animating: false,
        }
    }

    #[test]
    fn a_reversal_keeps_sampled_layers_and_settles_at_the_latest_target() {
        let now = Instant::now();
        let duration = MotionTokens::default().normal;
        let mut swap = Swap::default();
        let frame = sample_frame(now, true, false);
        swap.retarget(Some('1'), px(12.), px(-12.), &frame);
        swap.retarget(Some('2'), px(12.), px(-12.), &frame);

        let mut frame = sample_frame(now + duration / 2, true, false);
        let before = swap.sample(&mut frame);
        assert_eq!(before.len(), 2);
        assert!(frame.animating);
        swap.retarget(Some('1'), px(-12.), px(12.), &frame);
        assert_eq!(swap.sample(&mut frame), before);

        let mut frame = sample_frame(now + duration * 2, true, false);
        assert_eq!(swap.sample(&mut frame), vec![('1', Pose::VISIBLE)]);
        assert!(!frame.animating);
    }

    #[test]
    fn reduced_motion_cross_fades_in_place_and_unfocused_updates_finish() {
        let now = Instant::now();
        let mut swap = Swap::default();
        let mut frame = sample_frame(now, true, true);
        swap.retarget(Some("Saving"), px(2.), px(0.), &frame);
        swap.retarget(Some("Saved"), px(2.), px(0.), &frame);
        let samples = swap.sample(&mut frame);
        assert!(frame.animating);
        assert_eq!(
            samples,
            vec![
                ("Saving", Pose::VISIBLE),
                (
                    "Saved",
                    Pose {
                        offset: px(0.),
                        opacity: 0.
                    }
                ),
            ],
        );
        let mut frame = sample_frame(now + MotionTokens::default().fast, true, true);
        assert_eq!(swap.sample(&mut frame), vec![("Saved", Pose::VISIBLE)]);
        assert!(!frame.animating);

        let mut frame = sample_frame(now, false, false);
        swap.retarget(Some("Saving"), px(2.), px(0.), &frame);
        assert_eq!(swap.sample(&mut frame), vec![("Saving", Pose::VISIBLE)]);
        assert!(!frame.animating);
    }

    struct LabelHost {
        finished: bool,
    }

    impl Render for LabelHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (number, state) = if self.finished {
                ("100%", "Saved")
            } else {
                ("99%", "Saving")
            };
            h_flex()
                .child(RollingNumber::new("progress", number).reserve("100%"))
                .child(TextStateSwap::new("save", state).reserve(["Saving", "Saved"]))
                .child(
                    div()
                        .debug_selector(|| "following-control".into())
                        .child("Done"),
                )
        }
    }

    #[gpui_kit::test]
    fn mounted_labels_request_frames_only_during_an_active_swap(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (host, window) = cx.add_window_view(|_, _| LabelHost { finished: false });
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(window.is_window_active());
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        let initial_bounds = window.debug_bounds("following-control");
        assert!(initial_bounds.is_some_and(|bounds| bounds.origin.x > px(0.)));
        host.update(window, |host, cx| {
            host.finished = true;
            cx.notify();
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.simulate_next_frame(cx) > 0);
        });
        assert_eq!(window.debug_bounds("following-control"), initial_bounds);
        window
            .cx
            .background_executor
            .advance_clock(MotionTokens::default().normal);
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
        });
        assert_eq!(window.debug_bounds("following-control"), initial_bounds);
        window.deactivate_window();
        host.update(window, |host, cx| {
            host.finished = false;
            cx.notify();
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
        });
    }
}
