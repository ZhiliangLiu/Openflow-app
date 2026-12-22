use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant};

use gpui_kit::base::{MotionReveal, TestTextExt as _};
use gpui_kit::base::motion::{Presence, Transition, transition};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, ViewElement,
    Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::icons::{Concept, concept};
use crate::layout::WindowClass;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

use super::{focusable_row, scaled, typography};

#[derive(IntoElement)]
pub struct Field {
    id: Option<ElementId>,
    rejection_generation: u64,
    label: SharedString,
    description: Option<SharedString>,
    error: Option<SharedString>,
    required: bool,
    children: Vec<AnyElement>,
}

impl Field {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            rejection_generation: 0,
            label: label.into(),
            description: None,
            error: None,
            required: false,
            children: Vec::new(),
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn rejection_generation(mut self, generation: u64) -> Self {
        self.rejection_generation = generation;
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn error(mut self, error: Option<SharedString>) -> Self {
        self.error = error;
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

impl ParentElement for Field {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let feedback = self.id.as_ref().map(|id| {
            field_feedback(
                id,
                self.rejection_generation,
                self.error.is_some(),
                window,
                cx,
            )
        });
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let label_gap = scaled(theme.style.space.field_label_gap, cx);
        let detail_gap = scaled(theme.style.space.field_detail_gap, cx);
        let label = typography(div(), TypographyRole::FieldLabel, size, cx)
            .text_color(theme.colors.text.primary)
            .test_text(self.label.clone())
            .child(self.label);
        let mut labels = div()
            .flex()
            .items_center()
            .gap(scaled(theme.style.space.field_detail_gap / 2., cx));
        labels = labels.child(label);
        if self.required {
            labels = labels.child(
                typography(div(), TypographyRole::FieldLabel, size, cx)
                    .text_color(theme.colors.status.danger)
                    .child("*"),
            );
        }
        let mut details = div().flex().flex_col();
        let has_details = self.description.is_some() || self.error.is_some();
        if let Some(description) = self.description {
            details = details.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .pt(detail_gap)
                    .text_color(theme.colors.text.secondary)
                    .test_text(description.clone())
                    .child(description),
            );
        }
        if let Some(error) = self.error {
            let (opacity, height) = feedback
                .as_ref()
                .map_or((1., 1.), |feedback| (feedback.opacity, feedback.height));
            let error = typography(div(), TypographyRole::Caption, size, cx)
                .pt(detail_gap)
                .text_color(theme.colors.status.danger)
                .opacity(opacity)
                .test_text(error.clone())
                .child(error);
            details = details.child(match self.id.as_ref() {
                Some(id) if height < 1. => {
                    MotionReveal::new((id.clone(), "error-line"), height, error.into_any_element())
                        .into_any_element()
                }
                _ => error.into_any_element(),
            });
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().flex().flex_col().gap(label_gap).child(labels).map(|body| {
                let children = self.children.into_iter().map(hug_checkbox);
                let offset = feedback
                    .as_ref()
                    .map(|feedback| feedback.offset)
                    .filter(|offset| *offset != Pixels::ZERO);
                match offset {
                    Some(offset) => body.child(
                        div()
                            .relative()
                            .left(offset)
                            .flex()
                            .flex_col()
                            .gap(label_gap)
                            .children(children),
                    ),
                    None => body.children(children),
                }
            }))
            .when(has_details, |field| field.child(details))
            .when_some(
                feedback.and_then(|feedback| feedback.update),
                |field, (state, next)| {
                    field.on_children_prepainted(move |_, window, cx| {
                        let state = state.clone();
                        window.defer(cx, move |_, cx| state.update(cx, |state, _| *state = next));
                    })
                },
            )
    }
}

#[derive(Clone, Copy)]
struct Rejection {
    generation: u64,
    started_at: Option<Instant>,
    from: f32,
}

impl Rejection {
    fn sample(self, now: Instant, duration: Duration, active: bool) -> (f32, bool) {
        if let Some(start) = self.started_at
            && active
        {
            let elapsed = now.saturating_duration_since(start);
            if elapsed < duration {
                return (
                    rejection_offset(elapsed.div_duration_f32(duration), self.from),
                    true,
                );
            }
        }
        (0., false)
    }
}

fn rejection_offset(progress: f32, from: f32) -> f32 {
    let [first, second, third, fourth, last] = [from, -6., 5., -3., 0.];
    let position = progress.clamp(0., 1.) * 4.;
    let (left, right, fraction) = if position < 1. {
        (first, second, position)
    } else if position < 2. {
        (second, third, position - 1.)
    } else if position < 3. {
        (third, fourth, position - 2.)
    } else {
        (fourth, last, position - 3.)
    };
    left + (right - left) * fraction
}

struct FieldFeedback {
    offset: Pixels,
    opacity: f32,
    height: f32,
    update: Option<(gpui_kit::Entity<Rejection>, Rejection)>,
}

fn field_feedback(
    id: &ElementId,
    generation: u64,
    has_error: bool,
    window: &mut Window,
    cx: &mut App,
) -> FieldFeedback {
    let state = window.use_keyed_state((id.clone(), "rejection"), cx, |_, _| Rejection {
        generation,
        started_at: None,
        from: 0.,
    });
    let previous = *state.read(cx);
    let now = cx.background_executor().now();
    let active = window.is_window_active();
    let animate_shake = active && !cx.reduce_motion() && has_error;
    let motion = cx.global::<AppTheme>().style.motion;
    let duration = motion.emphasis.mul_f32(1.5);
    let (current, _) = previous.sample(now, duration, animate_shake);
    let next =
        if generation != previous.generation || (!animate_shake && previous.started_at.is_some()) {
            Some(Rejection {
                generation,
                started_at: (animate_shake && generation > previous.generation).then_some(now),
                from: current,
            })
        } else {
            None
        };
    let (offset, running) = next
        .unwrap_or(previous)
        .sample(now, duration, animate_shake);
    if running {
        Presence::new((id.clone(), format!("rejection-{generation}")), true)
            .transition(Transition::new(duration))
            .sample(window, cx);
    }
    let target = if has_error { 1. } else { 0. };
    let opacity = motion::transition(
        (id.clone(), "error-opacity"),
        target,
        if active && has_error {
            MotionDuration::Fast
        } else {
            MotionDuration::Instant
        },
        MotionEasing::Enter,
        MotionChannel::Opacity,
        window,
        cx,
    );
    let height_policy = motion::transition_policy(
        if active && has_error {
            MotionDuration::Emphasis
        } else {
            MotionDuration::Instant
        },
        MotionEasing::Move,
        MotionChannel::Spatial,
        cx,
    );
    let height = transition(
        (id.clone(), "error-height"),
        target,
        height_policy,
        window,
        cx,
    );
    FieldFeedback {
        offset: gpui_kit::px(offset),
        opacity,
        height,
        update: next.map(|next| (state, next)),
    }
}

fn hug_checkbox(mut child: AnyElement) -> AnyElement {
    if child.downcast_mut::<ViewElement<Checkbox>>().is_some() {
        div()
            .w_full()
            .flex()
            .items_start()
            .child(child)
            .into_any_element()
    } else {
        child
    }
}

#[derive(IntoElement, Default)]
pub struct FieldRow {
    children: Vec<AnyElement>,
}

impl FieldRow {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for FieldRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FieldRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let gap = scaled(cx.global::<AppTheme>().style.space.field_gap, cx);
        div().w_full().flex().items_start().gap(gap).children(
            self.children
                .into_iter()
                .map(|child| div().flex_1().min_w_0().child(child)),
        )
    }
}

#[derive(IntoElement)]
pub struct FormSection {
    id: ElementId,
    title: Option<SharedString>,
    description: Option<SharedString>,
    collapsible: bool,
    children: Vec<AnyElement>,
}

impl FormSection {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            collapsible: false,
            children: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }
}

impl ParentElement for FormSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FormSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let label_gap = scaled(theme.style.space.field_label_gap, cx);
        let detail_gap = scaled(theme.style.space.field_detail_gap, cx);
        let field_gap = scaled(theme.style.space.field_gap, cx);
        let control_inset = scaled(theme.style.space.control_padding_x, cx);
        let chevron_size = scaled(theme.style.size_metrics(Size::Small).icon, cx);
        let description_color = theme.colors.text.secondary;
        let expanded = (self.collapsible && self.title.is_some())
            .then(|| window.use_keyed_state((self.id.clone(), "expanded"), cx, |_, _| false));
        let open = match &expanded {
            Some(state) => *state.read(cx),
            None => true,
        };
        let mut section = div()
            .id(self.id.clone())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(label_gap);
        let collapsible = expanded.is_some();
        let progress = if collapsible {
            motion::transition(
                (self.id.clone(), "reveal-progress"),
                if open { 1.0_f32 } else { 0.0 },
                if window.is_window_active() {
                    MotionDuration::Emphasis
                } else {
                    MotionDuration::Instant
                },
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            )
            .clamp(0., 1.)
        } else {
            1.
        };
        let opacity = if collapsible {
            motion::transition(
                (self.id.clone(), "reveal-opacity"),
                if open { 1.0 } else { 0.0 },
                if window.is_window_active() {
                    MotionDuration::Normal
                } else {
                    MotionDuration::Instant
                },
                MotionEasing::Move,
                MotionChannel::Opacity,
                window,
                cx,
            )
        } else {
            1.
        };
        let rotation = if collapsible {
            motion::transition(
                (self.id.clone(), "chevron"),
                if open { 1.0_f32 } else { 0.0 },
                if window.is_window_active() {
                    MotionDuration::Normal
                } else {
                    MotionDuration::Instant
                },
                MotionEasing::Move,
                MotionChannel::Spatial,
                window,
                cx,
            )
        } else {
            1.
        };
        if let Some(title) = self.title {
            if let Some(state) = expanded {
                let header = focusable_row(
                    div()
                        .id((self.id.clone(), "toggle"))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(label_gap)
                        .py(detail_gap)
                        .cursor_default(),
                    title.clone(),
                    cx,
                )
                .aria_expanded(open)
                .on_click(move |_, _, cx| {
                    state.update(cx, |open, cx| {
                        *open = !*open;
                        cx.notify();
                    });
                });
                section = section.child(
                    div()
                        .w_full()
                        .border_t(theme.style.border.width)
                        .border_color(theme.border_hairline())
                        .pt(control_inset)
                        .child(
                            header
                                .child(
                                    Icon::new(concept(Concept::Expand))
                                        .with_size(Size::Size(chevron_size))
                                        .text_color(theme.colors.text.secondary)
                                        .rotate(gpui_kit::radians(FRAC_PI_2 * rotation)),
                                )
                                .child(
                                    typography(div(), TypographyRole::Control, size, cx)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.colors.text.primary)
                                        .test_text(title.clone())
                                        .child(title),
                                ),
                        ),
                );
            } else {
                section = section.child(
                    typography(div(), TypographyRole::SectionTitle, size, cx)
                        .test_text(title.clone())
                        .child(title),
                );
            }
        }
        if let Some(description) = self.description {
            section = section.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(description_color)
                    .test_text(description.clone())
                    .child(description),
            );
        }
        if progress > 0. || open {
            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(field_gap)
                .opacity(opacity)
                .children(self.children);
            if collapsible {
                section = section.child(MotionReveal::new(
                    (self.id, "body"),
                    progress,
                    body.into_any_element(),
                ));
            } else {
                section = section.child(body);
            }
        }
        section
    }
}

#[derive(IntoElement)]
pub struct SettingRow {
    title: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
    divider: bool,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            control: None,
            divider: true,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let label_gap = scaled(theme.style.space.field_detail_gap / 2., cx);
        let row_gap = scaled(theme.style.space.field_gap, cx);
        let row_padding = scaled(theme.style.space.row_padding_y, cx);
        let compact = WindowClass::from_width(window.viewport_size().width) == WindowClass::Compact;
        let mut label = div()
            .flex()
            .flex_col()
            .when(compact, |label| label.w_full())
            .when(!compact, |label| label.flex_1())
            .min_w_0()
            .gap(label_gap)
            .child(
                typography(div(), TypographyRole::Control, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(self.title),
            );
        if let Some(description) = self.description {
            label = label.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(description),
            );
        }
        div()
            .w_full()
            .flex()
            .when(compact, |row| row.flex_col().items_start())
            .when(!compact, |row| {
                row.flex_row().flex_wrap().items_center().justify_between()
            })
            .gap(row_gap)
            .pt(row_padding)
            .when(self.divider, |row| {
                row.pb(row_padding)
                    .border_b(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
            })
            .when(!self.divider, |row| row.pb_0())
            .child(label)
            .when_some(self.control, |row, control| {
                row.child(div().max_w_full().min_w_0().flex_shrink_0().child(control))
            })
    }
}

#[derive(IntoElement, Default)]
pub struct FormActions {
    leading: Option<AnyElement>,
    secondary: Option<AnyElement>,
    primary: Option<AnyElement>,
}

impl FormActions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn leading(mut self, action: impl IntoElement) -> Self {
        self.leading = Some(action.into_any_element());
        self
    }

    pub fn secondary(mut self, action: impl IntoElement) -> Self {
        self.secondary = Some(action.into_any_element());
        self
    }

    pub fn primary(mut self, action: impl IntoElement) -> Self {
        self.primary = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for FormActions {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let gap = scaled(cx.global::<AppTheme>().style.space.control_gap, cx);
        let top_gap = scaled(cx.global::<AppTheme>().style.space.field_gap, cx);
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(gap)
            .pt(top_gap)
            .child(
                div()
                    .flex_1()
                    .when_some(self.leading, |slot, action| slot.child(action)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(gap)
                    .when_some(self.secondary, |actions, action| actions.child(action))
                    .when_some(self.primary, |actions, action| actions.child(action)),
            )
    }
}

#[derive(IntoElement)]
pub struct FormActionsBand {
    child: AnyElement,
}

impl FormActionsBand {
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            child: child.into_any_element(),
        }
    }
}

impl RenderOnce for FormActionsBand {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let height = theme.style.layout.form_actions_height;
        div()
            .w_full()
            .h(height)
            .flex_shrink_0()
            .bg(theme.colors.surface.canvas)
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(self.child)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use theme::{MotionTokens, ThemePreference, ThemeRegistry};

    use super::{Field, Rejection, SettingRow, rejection_offset};

    #[test]
    fn setting_row_dividers_default_on_and_can_be_removed_for_the_last_row() {
        assert!(SettingRow::new("Language").divider);
        assert!(!SettingRow::new("Language").divider(false).divider);
        assert!(SettingRow::new("Language").divider(true).divider);
    }

    #[test]
    fn form_actions_band_uses_the_layout_height_token() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        assert_eq!(theme.style.layout.form_actions_height, gpui_kit::px(56.));
    }

    #[test]
    fn rejection_hits_each_keyframe_and_can_restart_from_the_sample() {
        for (progress, offset) in [(0., 0.), (0.25, -6.), (0.5, 5.), (0.75, -3.), (1., 0.)] {
            assert_eq!(rejection_offset(progress, 0.), offset);
        }
        let current = rejection_offset(0.4, 0.);
        assert_eq!(rejection_offset(0., current), current);
    }

    #[test]
    fn rejection_is_stationary_without_motion_or_after_playback() {
        let now = Instant::now();
        let duration = MotionTokens::default().emphasis;
        let rejection = Rejection {
            generation: 1,
            started_at: Some(now),
            from: 0.,
        };
        assert_eq!(
            rejection.sample(now + duration / 4, duration, true),
            (-6., true)
        );
        assert_eq!(
            rejection.sample(now + duration / 4, duration, false),
            (0., false)
        );
        assert_eq!(
            rejection.sample(now + duration, duration, true),
            (0., false)
        );
    }

    #[test]
    fn a_field_carries_its_error_and_required_marker() {
        let field = Field::new("Name")
            .description("Shown in the sidebar")
            .error(Some("Required".into()))
            .required();
        assert_eq!(field.description.as_deref(), Some("Shown in the sidebar"));
        assert_eq!(field.error.as_deref(), Some("Required"));
        assert!(field.required);
    }
}
