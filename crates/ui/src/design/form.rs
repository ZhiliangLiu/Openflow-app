use std::f32::consts::FRAC_PI_2;

use gpui_kit::base::MotionReveal;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Icon, IconName, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, ViewElement, Window, div,
};
use theme::{AppTheme, TypographyRole};

use crate::layout::WindowClass;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

use super::{focusable_row, typography};

#[derive(IntoElement)]
pub struct Field {
    label: SharedString,
    description: Option<SharedString>,
    error: Option<SharedString>,
    required: bool,
    children: Vec<AnyElement>,
}

impl Field {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            description: None,
            error: None,
            required: false,
            children: Vec::new(),
        }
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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let label = typography(div(), TypographyRole::FieldLabel, size, cx)
            .text_color(theme.colors.text.primary)
            .child(self.label);
        let mut labels = div().flex().items_center().gap_0p5();
        labels = labels.child(label);
        if self.required {
            labels = labels.child(
                typography(div(), TypographyRole::FieldLabel, size, cx)
                    .text_color(theme.colors.status.danger)
                    .child("*"),
            );
        }
        let mut details = div().flex().flex_col().gap_1();
        let has_details = self.description.is_some() || self.error.is_some();
        if let Some(description) = self.description {
            details = details.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(description),
            );
        }
        if let Some(error) = self.error {
            details = details.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.status.danger)
                    .child(error),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(labels)
                    .children(self.children.into_iter().map(hug_checkbox)),
            )
            .when(has_details, |field| field.child(details))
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
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div().w_full().flex().items_start().gap_3().children(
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
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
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
            .gap_1p5();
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
                        .flex()
                        .items_center()
                        .gap_1()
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
                    header
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .with_size(Size::Small)
                                .rotate(gpui_kit::radians(FRAC_PI_2 * rotation)),
                        )
                        .child(
                            typography(div(), TypographyRole::SectionTitle, size, cx).child(title),
                        ),
                );
            } else {
                section = section
                    .child(typography(div(), TypographyRole::SectionTitle, size, cx).child(title));
            }
        }
        if let Some(description) = self.description {
            section = section.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(description_color)
                    .child(description),
            );
        }
        if progress > 0. || open {
            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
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
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            control: None,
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
}

impl RenderOnce for SettingRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let compact = WindowClass::from_width(window.viewport_size().width) == WindowClass::Compact;
        let mut label = div()
            .flex()
            .flex_col()
            .when(compact, |label| label.w_full())
            .when(!compact, |label| label.flex_1())
            .min_w_0()
            .gap_0p5()
            .child(typography(div(), TypographyRole::Control, size, cx).child(self.title));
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
            .gap_3()
            .py_2p5()
            .border_b(theme.style.border.divider_width)
            .border_color(theme.border_hairline())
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
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_3()
            .child(
                div()
                    .flex_1()
                    .when_some(self.leading, |slot, action| slot.child(action)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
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
        let height = theme
            .style
            .size_metrics(theme.style.default_size)
            .button_height
            + theme.style.space.panel_padding * 2.;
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
    use super::Field;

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
